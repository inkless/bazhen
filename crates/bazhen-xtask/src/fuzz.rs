//! `cargo xtask fuzz-build`: builds the fuzz targets of the crates named, on the toolchain the Fuzz
//! workflow fuzzes them with, so that a pull request sees a target its change broke. A fuzz crate
//! is a workspace of its own, which no other gate builds.

use std::io::Write;
use std::path::PathBuf;

use crate::affected;
use crate::cli::Exit;
use crate::gate::{self, Env, Host, MEMBERS, Places, STALE_LOCK, gate_env};

/// The fuzz crates' toolchain, as `NAME=value` lines: `NIGHTLY`, the nightly libFuzzer's
/// instrumentation needs, and `CARGO_FUZZ`, cargo-fuzz's version. The workflows' fuzz-setup action
/// installs what it pins.
pub(crate) const PINS: &str = ".github/fuzz.env";

/// Where every fuzz crate builds: one folder, so that the dependencies they share build once.
/// Targets of the same name in two crates overwrite each other's binary there, which a build that
/// proves they compile and link doesn't mind; the Fuzz workflow, which runs them, builds each crate
/// in a folder of its own.
const TARGET_DIR: &str = "target/fuzz-build";

/// Which crates' fuzz targets to build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Crates {
    /// Every crate that has a fuzz crate.
    All,
    /// These crates, each of which must have one; none for `none`.
    Only(Vec<String>),
}

/// The crates `given` names: `all`, `none`, or crates separated by `,`, as `affected` prints them.
pub(crate) fn crates(given: &str) -> Result<Crates, String> {
    match given {
        "all" => Ok(Crates::All),
        "none" => Ok(Crates::Only(Vec::new())),
        _ => {
            let names: Vec<String> = given.split(',').map(str::to_owned).collect();
            if names.iter().any(String::is_empty) {
                return Err(format!(
                    "--crates takes all, none, or crates separated by `,`, not \"{given}\""
                ));
            }
            Ok(Crates::Only(names))
        }
    }
}

/// The value of `name` in `pins`, the text of `PINS`.
fn pin(pins: &str, name: &str) -> Result<String, String> {
    pins.lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("{PINS} pins no {name}"))
}

/// Builds the fuzz targets of `crates`, each crate's lockfile checked first on the nightly, as the
/// Fuzz workflow checks it: a lock only the nightly's cargo calls stale would pass on stable. A crate that fails doesn't stop the ones after it: the run fails at the end, naming
/// each.
pub(crate) fn run(
    crates: &Crates,
    env: Env,
    places: &Places,
    host: &mut impl Host,
    err: &mut impl Write,
) -> Exit {
    let env = gate_env(env);
    let refusals = gate::config_failures(places, host);
    if !refusals.is_empty() {
        let _ = writeln!(err, "{}", refusals.join("\n"));
        return Exit::Failed;
    }
    let found = toolchain(places, &env, host).and_then(|nightly| {
        let fuzzed = fuzz_crates(crates, places, &env, host)?;
        Ok((nightly, fuzzed))
    });
    let (nightly, fuzzed) = match found {
        Ok(found) => found,
        Err(why) => {
            let _ = writeln!(err, "fuzz-build: {why}");
            return Exit::Failed;
        }
    };
    let toolchain = format!("+{nightly}");
    let target_dir = places.root.join(TARGET_DIR);
    let target_dir = target_dir.to_string_lossy();
    let mut failures = Vec::new();
    for (name, fuzz_dir) in &fuzzed {
        let manifest = fuzz_dir.join("Cargo.toml");
        let shown = manifest.strip_prefix(&places.root).unwrap_or(&manifest);
        let path = manifest.to_string_lossy();
        let locked = [
            "cargo",
            &toolchain,
            "metadata",
            "--locked",
            "--format-version",
            "1",
            "--manifest-path",
            &path,
        ];
        match host.output_or_stderr(&locked, &env) {
            Ok(Ok(_)) => {}
            Ok(Err(stderr)) if stderr.contains(STALE_LOCK) => {
                failures.push(gate::stale_lock_advice(shown));
                continue;
            }
            Ok(Err(stderr)) => {
                failures.push(format!(
                    "{name}: cargo metadata --locked couldn't resolve {}:\n{}",
                    shown.display(),
                    stderr.trim_end()
                ));
                continue;
            }
            Err(error) => {
                failures.push(format!("{name}: cargo metadata: {error}"));
                continue;
            }
        }
        let dir = fuzz_dir.to_string_lossy();
        let build = [
            "cargo",
            &toolchain,
            "fuzz",
            "build",
            "--fuzz-dir",
            &dir,
            "--target-dir",
            &target_dir,
        ];
        let _ = writeln!(err, "fuzz-build: {name}");
        match host.run(&build, &env, false) {
            Ok(status) if status.success() => {}
            Ok(_) => failures.push(format!("{name}: its fuzz targets didn't build")),
            Err(error) => failures.push(format!("{name}: cargo fuzz build: {error}")),
        }
    }
    if failures.is_empty() {
        let _ = writeln!(
            err,
            "fuzz-build: built the fuzz targets of {} crates",
            fuzzed.len()
        );
        return Exit::Done;
    }
    let _ = writeln!(err, "fuzz-build: failed:\n{}", failures.join("\n"));
    Exit::Failed
}

/// The nightly `PINS` names, once cargo-fuzz answers on it at the version `PINS` names too.
fn toolchain(places: &Places, env: &Env, host: &mut impl Host) -> Result<String, String> {
    let pins = host
        .read(&places.root.join(PINS))?
        .ok_or_else(|| format!("no {PINS}"))?;
    let (nightly, cargo_fuzz) = (pin(&pins, "NIGHTLY")?, pin(&pins, "CARGO_FUZZ")?);
    let toolchain = format!("+{nightly}");
    let version = host
        .output(&["cargo", &toolchain, "fuzz", "--version"], env)
        .map_err(|e| e.to_string())?;
    let wanted = format!("cargo-fuzz {cargo_fuzz}");
    if version.as_deref().map(str::trim) != Some(wanted.as_str()) {
        return Err(format!(
            "it builds with {wanted} on {nightly}, which {PINS} pins; found {}. Install them \
             once: rustup toolchain install {nightly} --profile minimal, and cargo {toolchain} \
             install --locked cargo-fuzz@{cargo_fuzz}",
            version.as_deref().map_or("none", str::trim)
        ));
    }
    Ok(nightly)
}

/// The crates `crates` names, each with its fuzz crate's folder, in the order of their names.
fn fuzz_crates(
    crates: &Crates,
    places: &Places,
    env: &Env,
    host: &mut impl Host,
) -> Result<Vec<(String, PathBuf)>, String> {
    let json = host
        .output(MEMBERS, env)
        .map_err(|e| e.to_string())?
        .ok_or("cargo metadata, which names the crates, failed")?;
    let graph = affected::graph(&json)?;
    let fuzz_dir = |dir: &str| -> Result<Option<PathBuf>, String> {
        let folder = places.root.join(dir).join("fuzz");
        Ok(host
            .read(&folder.join("Cargo.toml"))?
            .map(|_| folder.clone()))
    };
    let mut found = Vec::new();
    match crates {
        Crates::All => {
            for (name, member) in &graph {
                if let Some(folder) = fuzz_dir(&member.dir)? {
                    found.push((name.clone(), folder));
                }
            }
            if found.is_empty() {
                return Err("no crate has a fuzz crate".to_owned());
            }
        }
        Crates::Only(names) => {
            for name in names {
                let member = graph
                    .get(name)
                    .ok_or_else(|| format!("{name} is no crate of the workspace"))?;
                let folder = fuzz_dir(&member.dir)?
                    .ok_or_else(|| format!("{name} has no fuzz crate, {}fuzz/", member.dir))?;
                found.push((name.clone(), folder));
            }
            found.sort();
            found.dedup();
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io;
    use std::path::Path;

    use super::*;
    use crate::gate::{Status, exited};

    /// A repository at `/r` whose crates are `a`, `b` and `c`, of which `a` and `c` have fuzz
    /// crates. It records each command it runs, by its words, and fails those `failing` begins.
    struct Repo {
        files: BTreeMap<PathBuf, String>,
        cargo_fuzz: Option<&'static str>,
        locks: BTreeMap<&'static str, &'static str>,
        failing: Vec<&'static str>,
        ran: Vec<String>,
    }

    const SHARED_BINARY: &str = "/r/target/fuzz-build/x86_64-unknown-linux-gnu/release/proc_stat";

    const PINNED: &str =
        "# The fuzz crates' toolchain.\nNIGHTLY=nightly-2026-11-01\nCARGO_FUZZ=0.13.2\n";

    const MEMBERS_JSON: &str = r#"{"workspace_root": "/r", "packages": [
        {"name": "a", "manifest_path": "/r/crates/a/Cargo.toml", "dependencies": [], "targets": []},
        {"name": "b", "manifest_path": "/r/crates/b/Cargo.toml", "dependencies": [], "targets": []},
        {"name": "c", "manifest_path": "/r/crates/c/Cargo.toml", "dependencies": [], "targets": []}
    ]}"#;

    impl Repo {
        fn new() -> Self {
            let files = [
                ("/r/.github/fuzz.env", PINNED),
                ("/r/crates/a/fuzz/Cargo.toml", "[package]"),
                ("/r/crates/c/fuzz/Cargo.toml", "[package]"),
            ]
            .map(|(path, text)| (PathBuf::from(path), text.to_owned()))
            .into();
            Self {
                files,
                cargo_fuzz: Some("cargo-fuzz 0.13.2\n"),
                locks: BTreeMap::new(),
                failing: Vec::new(),
                ran: Vec::new(),
            }
        }

        fn build(&mut self, crates: &Crates) -> (Exit, String) {
            let places = Places {
                root: PathBuf::from("/r"),
                cargo_home: PathBuf::from("/home/u/.cargo"),
            };
            let mut err = Vec::new();
            let exit = run(crates, Env::new(), &places, self, &mut err);
            (exit, String::from_utf8(err).unwrap())
        }

        /// The fuzz builds it ran, by crate, and whether each ran after its lock check.
        fn built(&self) -> Vec<(String, bool)> {
            self.ran
                .iter()
                .enumerate()
                .filter_map(|(i, line)| {
                    let dir = line
                        .strip_prefix("cargo +nightly-2026-11-01 fuzz build --fuzz-dir /r/crates/")?
                        .strip_suffix("/fuzz --target-dir /r/target/fuzz-build")?;
                    let checked = format!(
                        "cargo +nightly-2026-11-01 metadata --locked --format-version 1 \
                         --manifest-path /r/crates/{dir}/fuzz/Cargo.toml"
                    );
                    Some((dir.to_owned(), self.ran[..i].contains(&checked)))
                })
                .collect()
        }
    }

    impl Host for Repo {
        fn sandboxed(&self) -> bool {
            false
        }
        fn read(&self, path: &Path) -> Result<Option<String>, String> {
            Ok(self.files.get(path).cloned())
        }
        fn run(&mut self, argv: &[&str], _: &Env, _: bool) -> io::Result<Status> {
            let line = argv.join(" ");
            let fails = self.failing.iter().any(|f| line.contains(f));
            // Every fuzz crate has a target of one name, which a build leaves in the shared
            // target directory, as bazhen-holder's and bazhen-pid's `proc_stat` do.
            if line.contains(" fuzz build ") && !fails {
                self.files
                    .insert(PathBuf::from(SHARED_BINARY), String::new());
            }
            self.ran.push(line);
            Ok(exited(i32::from(fails)))
        }
        fn output(&mut self, argv: &[&str], _: &Env) -> io::Result<Option<String>> {
            let line = argv.join(" ");
            self.ran.push(line.clone());
            Ok(match line.as_str() {
                "cargo +nightly-2026-11-01 fuzz --version" => self.cargo_fuzz.map(str::to_owned),
                _ if argv == MEMBERS => Some(MEMBERS_JSON.to_owned()),
                _ => None,
            })
        }
        fn output_or_stderr(
            &mut self,
            argv: &[&str],
            _: &Env,
        ) -> io::Result<Result<String, String>> {
            let line = argv.join(" ");
            self.ran.push(line.clone());
            let stale = self.locks.iter().find(|(dir, _)| line.contains(*dir));
            Ok(stale.map_or(Ok("{}".to_owned()), |(_, stderr)| Err((*stderr).to_owned())))
        }
        fn write(&mut self, _: &Path, _: &str) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
        fn remove(&mut self, _: &Path) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    fn only(names: &[&str]) -> Crates {
        Crates::Only(names.iter().map(|n| (*n).to_owned()).collect())
    }

    fn built(names: &[&str]) -> Vec<(String, bool)> {
        names.iter().map(|n| ((*n).to_owned(), true)).collect()
    }

    #[test]
    fn reads_the_crates_as_affected_prints_them() {
        assert_eq!(crates("all"), Ok(Crates::All));
        assert_eq!(crates("none"), Ok(only(&[])));
        assert_eq!(crates("a,b"), Ok(only(&["a", "b"])));
        for wrong in ["", "a,", ",a", "a,,b"] {
            assert!(crates(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn builds_every_fuzz_crate_on_the_pinned_nightly_after_checking_its_lock() {
        let mut repo = Repo::new();
        let (exit, err) = repo.build(&Crates::All);
        assert_eq!(exit, Exit::Done, "{err}");
        assert_eq!(repo.built(), built(&["a", "c"]));
    }

    #[test]
    fn builds_only_the_crates_named() {
        let mut repo = Repo::new();
        assert_eq!(repo.build(&only(&["c"])).0, Exit::Done);
        assert_eq!(repo.built(), built(&["c"]));
        let mut repo = Repo::new();
        assert_eq!(repo.build(&only(&[])).0, Exit::Done);
        assert_eq!(repo.built(), built(&[]));
    }

    #[test]
    fn refuses_a_crate_that_is_none_or_has_no_fuzz_crate_before_building_any() {
        for (named, why) in [("b", "b has no fuzz crate"), ("z", "z is no crate")] {
            let mut repo = Repo::new();
            let (exit, err) = repo.build(&only(&["a", named]));
            assert_eq!(exit, Exit::Failed, "{named}");
            assert!(err.contains(why), "{named}: {err}");
            assert_eq!(repo.built(), built(&[]), "{named}");
        }
    }

    #[test]
    fn fails_a_stale_lock_with_its_own_message_and_goes_on_to_the_next_crate() {
        let mut repo = Repo::new();
        repo.locks.insert(
            "crates/a/",
            "error: cannot update the lock file because --locked was passed",
        );
        let (exit, err) = repo.build(&Crates::All);
        assert_eq!(exit, Exit::Failed);
        assert!(
            err.contains("crates/a/fuzz's Cargo.lock isn't current"),
            "{err}"
        );
        assert_eq!(repo.built(), built(&["c"]));
        // A lock cargo can't resolve, for another reason, is told apart from a stale one.
        let mut repo = Repo::new();
        repo.locks
            .insert("crates/a/", "error: failed to parse manifest");
        let (exit, err) = repo.build(&Crates::All);
        assert_eq!(exit, Exit::Failed);
        assert!(
            err.contains("couldn't resolve crates/a/fuzz/Cargo.toml"),
            "{err}"
        );
        assert!(err.contains("failed to parse manifest"), "{err}");
        assert!(!err.contains("isn't current"), "{err}");
    }

    #[test]
    fn names_every_crate_whose_targets_didnt_build() {
        let mut repo = Repo::new();
        repo.failing = vec!["crates/a/fuzz", "crates/c/fuzz"];
        let (exit, err) = repo.build(&Crates::All);
        assert_eq!(exit, Exit::Failed);
        assert_eq!(repo.built(), built(&["a", "c"]));
        for name in ["a", "c"] {
            assert!(
                err.contains(&format!("{name}: its fuzz targets didn't build")),
                "{err}"
            );
        }
        let mut repo = Repo::new();
        repo.failing = vec!["crates/c/fuzz"];
        let (exit, err) = repo.build(&Crates::All);
        assert_eq!(exit, Exit::Failed);
        assert!(!err.contains("a: its fuzz"), "{err}");
    }

    #[test]
    fn fails_a_crate_whose_build_failed_though_another_left_a_target_of_its_name() {
        let mut repo = Repo::new();
        repo.failing = vec!["crates/c/fuzz"];
        let (exit, err) = repo.build(&Crates::All);
        assert!(repo.files.contains_key(Path::new(SHARED_BINARY)));
        assert_eq!(exit, Exit::Failed, "{err}");
        assert!(err.contains("c: its fuzz targets didn't build"), "{err}");
    }

    #[test]
    fn builds_nothing_without_the_pinned_toolchain() {
        for (cargo_fuzz, pins) in [
            (None, PINNED),
            (Some("cargo-fuzz 0.12.0\n"), PINNED),
            (Some("cargo-fuzz 0.13.2\n"), "CARGO_FUZZ=0.13.2\n"),
            (Some("cargo-fuzz 0.13.2\n"), "NIGHTLY=nightly-2026-11-01\n"),
            (Some("cargo-fuzz 0.13.2\n"), "NIGHTLY=\nCARGO_FUZZ=0.13.2\n"),
        ] {
            let mut repo = Repo::new();
            repo.cargo_fuzz = cargo_fuzz;
            repo.files
                .insert(PathBuf::from("/r/.github/fuzz.env"), pins.to_owned());
            let (exit, err) = repo.build(&Crates::All);
            assert_eq!(exit, Exit::Failed, "{cargo_fuzz:?} {pins:?}");
            assert!(err.starts_with("fuzz-build: "), "{err}");
            assert_eq!(repo.built(), built(&[]), "{cargo_fuzz:?} {pins:?}");
        }
        let mut repo = Repo::new();
        repo.files.remove(Path::new("/r/.github/fuzz.env"));
        assert_eq!(repo.build(&Crates::All).0, Exit::Failed);
    }
}
