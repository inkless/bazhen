//! The TypeScript script and this crate's binary, run side by side: each prints the same docker
//! commands for a `--dry-run`, and refuses the same command lines and settings before anything is
//! built. A dry run starts nothing, so it runs anywhere.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

/// How a leg ended: its exit code and what it printed on stdout.
type Ended = (Option<i32>, String);

/// The repository this crate is in.
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Each implementation, as the command that starts it.
fn legs() -> Vec<(&'static str, Command)> {
    let mut node = Command::new("node");
    node.arg(repository().join("scripts/test-real.ts"));
    vec![
        ("ts", node),
        ("rust", Command::new(env!("CARGO_BIN_EXE_bazhen-test-real"))),
    ]
}

/// A repository of its own for one case, with the files a run reads its pins from.
struct Fixture {
    dir: PathBuf,
}

static FIXTURES: AtomicUsize = AtomicUsize::new(0);

impl Fixture {
    /// `files` replace the pinned ones of the same path.
    fn new(files: &[(&str, &str)]) -> Result<Self> {
        let n = FIXTURES.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("test-real-dual-{}-{n}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        // The real pins of the cargo tools, which the script reads from its own tree.
        let tools = fs::read_to_string(repository().join("crates/bazhen-xtask/rust-tools.json"))?;
        let pinned = [
            (".nvmrc", "26.13.0\n"),
            ("package.json", r#"{"packageManager":"pnpm@12.16.1"}"#),
            (
                "tests/e2e/package.json",
                r#"{"devDependencies":{"@playwright/test":"1.65.1"}}"#,
            ),
            ("crates/bazhen-xtask/rust-tools.json", tools.as_str()),
        ];
        for (path, text) in pinned {
            let text = files
                .iter()
                .find(|(file, _)| *file == path)
                .map_or(text, |(_, text)| text);
            let path = dir.join(path);
            fs::create_dir_all(path.parent().ok_or("a pin with no parent")?)?;
            fs::write(path, text)?;
        }
        let init = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&dir)
            .env_clear()
            .envs(base_env())
            .status()?;
        if !init.success() {
            return Err("git init failed".into());
        }
        Ok(Self { dir })
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // A dir left behind is temp's to clear.
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// What every leg gets of this process's environment: no user's git config, no budget set.
fn base_env() -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = ["PATH", "HOME"]
        .into_iter()
        .filter_map(|name| std::env::var_os(name).map(|value| (name.into(), value)))
        .collect();
    env.push(("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()));
    env.push(("GIT_CONFIG_NOSYSTEM".into(), "1".into()));
    env
}

/// Each leg's end for `args`, in `fixture`, with `vars` set.
fn ran(
    fixture: &Fixture,
    args: &[&str],
    vars: &[(&str, &str)],
) -> Result<Vec<(&'static str, Ended)>> {
    legs()
        .into_iter()
        .map(|(name, mut command)| {
            let out = command
                .args(args)
                .current_dir(&fixture.dir)
                .env_clear()
                .envs(base_env())
                .envs(vars.iter().map(|(k, v)| (*k, *v)))
                .output()?;
            Ok((name, (out.status.code(), String::from_utf8(out.stdout)?)))
        })
        .collect()
}

/// Files, or variables, a case sets, by name.
type Set = &'static [(&'static str, &'static str)];
/// A case: its arguments, the pinned files it replaces, and the variables it sets.
type Case = (&'static [&'static str], Set, Set);

const BUDGETS: [(&str, &str); 2] = [("BZ_TEST_CPUS", "3"), ("BZ_TEST_MEMORY", "5")];

/// Each leg's end for each case, a case its args and the files and budgets it sets.
fn each(cases: &[Case]) -> Result<Vec<Vec<(&'static str, Ended)>>> {
    cases
        .iter()
        .map(|(args, files, vars)| {
            ran(
                &Fixture::new(files)?,
                args,
                if vars.is_empty() { &BUDGETS } else { vars },
            )
        })
        .collect()
}

#[test]
fn prints_the_same_docker_commands_for_a_dry_run() {
    let cases: [Case; 6] = [
        (&["--dry-run"], &[], &[]),
        (&["falsify", "api", "falsify", "--dry-run"], &[], &[]),
        (&["--dry-run", "soak"], &[], &[]),
        (&["falsify", "--base", "gz/below", "--dry-run"], &[], &[]),
        (
            &[
                "mutants",
                "--group",
                "signal",
                "--shard",
                "1/3",
                "--dry-run",
            ],
            &[],
            &[],
        ),
        (
            &[
                "mutants",
                "--group",
                "rest",
                "--only",
                r"^a\.rs:(?:10|12):",
                "--dry-run",
            ],
            &[],
            &[],
        ),
    ];
    for (case, legs) in cases.iter().zip(each(&cases).unwrap()) {
        let [(_, ts), (_, rust)] = legs.as_slice() else {
            panic!("two legs")
        };
        assert_eq!(ts.0, Some(0), "{:?}: {ts:?}", case.0);
        assert!(ts.1.starts_with("docker build "), "{:?}: {ts:?}", case.0);
        assert_eq!(rust, ts, "{:?}", case.0);
    }
}

#[test]
fn refuses_the_same_command_lines_and_settings_before_anything_is_built() {
    const NO_MANAGER: Set = &[("package.json", "{}")];
    const NO_PLAYWRIGHT: Set = &[("tests/e2e/package.json", r#"{"devDependencies":{}}"#)];
    let cases: [Case; 17] = [
        (&["api", "lint", "--dry-run"], &[], &[]),
        (&["falsify", "--base", "--dry-run"], &[], &[]),
        (&["falsify", "--base", "--group", "--dry-run"], &[], &[]),
        (&["api", "--group", "signal", "--dry-run"], &[], &[]),
        (&["mutants", "--dry-run"], &[], &[]),
        (&["api", "--shard", "1/2", "--dry-run"], &[], &[]),
        (&["api", "--only", "x", "--dry-run"], &[], &[]),
        (&["mutants", "--group", "everything", "--dry-run"], &[], &[]),
        (&["mutants", "--group", "macos", "--dry-run"], &[], &[]),
        (
            &["mutants", "--group", "rest", "--only", "", "--dry-run"],
            &[],
            &[],
        ),
        (
            &["mutants", "--group", "rest", "--only", "(", "--dry-run"],
            &[],
            &[],
        ),
        (
            &["mutants", "--group", "rest", "--only", "[", "--dry-run"],
            &[],
            &[],
        ),
        (&["api", "--dry-run"], &[], &[("BZ_TEST_CPUS", "0.05")]),
        (&["api", "--dry-run"], &[], &[("BZ_TEST_CPUS", "abc")]),
        (&["api", "--dry-run"], &[], &[("BZ_TEST_MEMORY", "0.5")]),
        (&["api", "--dry-run"], NO_MANAGER, &[]),
        (&["api", "--dry-run"], NO_PLAYWRIGHT, &[]),
    ];
    for (case, legs) in cases.iter().zip(each(&cases).unwrap()) {
        let ends: Vec<&Ended> = legs.iter().map(|(_, ended)| ended).collect();
        assert_eq!(
            ends,
            [&(Some(1), String::new()); 2],
            "{:?} {:?}",
            case.0,
            case.2
        );
    }
}
