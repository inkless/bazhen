//! The holder's mutant sweep over a throwaway tree with a holder crate of three functions, stub
//! cargo-mutants and nextest on PATH, and the real capped from the repository.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use bazhen_falsify::holder_mutants::{Equivalent, Group, Tree, sweep};
use bazhen_falsify::rust_half::Unjudged;
use bazhen_rails::Env;
use serde_json::{Value, json};

use crate::fixture::{Fx, Result, lines, write};

const CHILD: &str = "crates/bazhen-holder/src/child.rs";
const RING: &str = "crates/bazhen-holder/src/ring.rs";
const CHILD_RS: &str = "pub fn ends() -> bool {\n    true\n}\n\npub fn reap() -> u8 {\n    1\n}\n\npub fn wait() -> u8 {\n    2\n}\n";
const UNCOMMITTED: &str = "\n// an edit the sweep must keep\n";
const RAIL_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// `cargo-mutants`: the tree's mutants.json, only when asked for the holder's.
const STUB_MUTANTS: &str = r#"#!/bin/sh
echo "MUTANTS: $*" >> "$STUB_LOG"
case "$*" in *"--package bazhen-holder"*) cat mutants.json ;; *) exit 1 ;; esac
"#;

/// `cargo-nextest`: lists holder-tests.txt as the holder's tests and chaos-tests.txt as the stand-in
/// daemon's, and runs those a filter names, failing each on the line of kills.txt whose marker the
/// holder's source holds. It logs whether each run's profile ends it at its first failure.
const STUB_NEXTEST: &str = r#"#!/bin/sh
if [ "$2" = run ]; then
  [ "${NEXTEST_EXPERIMENTAL_LIBTEST_JSON:-}" = 1 ] || exit 101
  echo "RUN: $*" >> "$STUB_LOG"
  for arg in "$@"; do
    case "$arg" in falsify:*) echo "PROFILE: $(grep fail-fast "${arg#falsify:}")" >> "$STUB_LOG" ;; esac
  done
  run() {
    while read -r name; do
      at=""
      while IFS='|' read -r marker test; do
        if [ "$test" = "$name" ] && grep -q "$marker" crates/bazhen-holder/src/*.rs; then at=1; fi
      done < kills.txt
      if [ -n "$at" ]; then
        printf '{"type":"test","event":"failed","name":"%s$%s","stdout":"thread panicked at %s:\\nassertion failed: %s"}\n' "$1" "$name" "$2" "$name"
      else
        printf '{"type":"test","event":"ok","name":"%s$%s"}\n' "$1" "$name"
      fi
    done < "$3"
  }
  case "$*" in *"package(bazhen-holder)"*) run bazhen-holder::bazhen_holder crates/bazhen-holder/src/lib.rs:9:5 holder-tests.txt ;; esac
  case "$*" in *"package(bazhen-stand-in-daemon)"*) run bazhen-stand-in-daemon::chaos crates/bazhen-stand-in-daemon/tests/chaos.rs:9:5 chaos-tests.txt ;; esac
  exit 0
fi
suite() {
  printf '"%s":{"package-name":"%s","binary-name":"%s","testcases":{' "$1" "$2" "$3"
  sep=""
  while read -r name; do printf '%s"%s":{}' "$sep" "$name"; sep=","; done < "$4"
  printf '}}'
}
printf '{"rust-suites":{'
suite bazhen-holder bazhen-holder bazhen_holder holder-tests.txt
printf ','
suite bazhen-stand-in-daemon::chaos bazhen-stand-in-daemon chaos chaos-tests.txt
printf '}}'
"#;

/// A listing entry for the mutant `name` of `file`, which makes its line `line`, `from`, into `to`.
fn mutant(file: &str, line: usize, what: &str, from: &str, to: &str) -> Value {
    let name = format!("{file}:{line}:5: {what}");
    let start = line - 1;
    json!({
        "name": name,
        "file": file,
        "diff": format!(
            "--- {file}\n+++ {what}\n@@ -{start},3 +{start},3 @@\n{}\n-{from}\n+{to}\n }}\n",
            match line { 2 => " pub fn ends() -> bool {", 6 => " pub fn reap() -> u8 {", _ => " pub fn wait() -> u8 {" },
        ),
    })
}

fn name(file: &str, line: usize, what: &str) -> String {
    format!("{file}:{line}:5: {what}")
}

/// The holder's tree: committed, then with an uncommitted edit to the mutated file.
fn holder_tree(fx: &Fx) -> Result<()> {
    for (stub, text) in [
        ("cargo-mutants", STUB_MUTANTS),
        ("cargo-nextest", STUB_NEXTEST),
    ] {
        write(&fx.root, &format!("bin/{stub}"), text)?;
        fs::set_permissions(
            fx.root.join("bin").join(stub),
            fs::Permissions::from_mode(0o755),
        )?;
    }
    let repo = &fx.repo;
    let mutants = [
        mutant(
            CHILD,
            2,
            "replace ends -> bool with false",
            "    true",
            "    false // CAUGHT",
        ),
        mutant(
            CHILD,
            6,
            "replace reap -> u8 with 0",
            "    1",
            "    0 // CHAOS",
        ),
        mutant(
            CHILD,
            10,
            "replace wait -> u8 with 0",
            "    2",
            "    0 // MISSED",
        ),
        mutant(
            CHILD,
            10,
            "replace wait -> u8 with 7",
            "    2",
            "    7 // EQUIVALENT",
        ),
        mutant(
            RING,
            2,
            "replace ends -> bool with false",
            "    true",
            "    false // CAUGHT",
        ),
    ];
    let files = [
        ("Cargo.toml", "[workspace]\n".to_owned()),
        ("crates/bazhen-holder/Cargo.toml", "[package]\n".to_owned()),
        (
            "crates/bazhen-stand-in-daemon/Cargo.toml",
            "[package]\n".to_owned(),
        ),
        (CHILD, CHILD_RS.to_owned()),
        (RING, CHILD_RS.to_owned()),
        ("mutants.json", Value::from(mutants.to_vec()).to_string()),
        ("holder-tests.txt", lines(&["kills", "reaps"])),
        ("chaos-tests.txt", lines(&["survives_a_lost_child"])),
        (
            "kills.txt",
            lines(&["CAUGHT|kills", "CHAOS|survives_a_lost_child"]),
        ),
    ];
    let mut add = vec!["add"];
    for (file, text) in &files {
        write(repo, file, text)?;
        add.push(file);
    }
    fx.git(repo, &add)?;
    fx.git(repo, &["commit", "--quiet", "-m", "feat: holder"])?;
    write(repo, CHILD, &format!("{CHILD_RS}{UNCOMMITTED}"))?;
    Ok(())
}

const EQUIVALENT: Equivalent = Equivalent {
    re: r"^crates/bazhen-holder/src/child\.rs:[0-9]+:5: replace wait -> u8 with 7$",
    on: Some("    2"),
    count: 1,
    why: "a fixture's",
};

/// Sweeps `group` of the fixture's tree with `equivalents`: what it printed, or why it refused.
fn swept(
    fx: &Fx,
    group: Group,
    equivalents: &[Equivalent],
    extra: &[(&str, &str)],
) -> Result<Result<Vec<String>, Unjudged>> {
    let env: Env = fx.env(extra).into_iter().collect();
    let rail_root = Path::new(RAIL_ROOT).canonicalize()?;
    let tree = Tree {
        root: &fx.repo,
        rail_root: &rail_root,
        env: &env,
        equivalents,
    };
    let mut printed = Vec::new();
    let done = sweep(tree, group, None, None, &mut |line| {
        printed.push(line.to_owned());
    });
    Ok(done.map(|()| printed))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_each_mutant_of_a_group_by_the_holder_s_tests_then_the_chaos_tests_and_puts_back_the_tree()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fx = Fx::new()?;
    holder_tree(&fx)?;
    let printed = swept(&fx, Group::Signal, &[EQUIVALENT], &[])?.map_err(|e| e.to_string())?;
    let verdicts: Vec<(&str, &str)> = printed
        .iter()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            Some((fields.next()?, fields.next()?))
        })
        .collect();
    let caught = name(CHILD, 2, "replace ends -> bool with false");
    let suite = name(CHILD, 6, "replace reap -> u8 with 0");
    let missed = name(CHILD, 10, "replace wait -> u8 with 0");
    assert_eq!(
        verdicts,
        [
            ("caught", caught.as_str()),
            ("suite", suite.as_str()),
            ("missed", missed.as_str()),
        ],
        "{printed:#?}"
    );
    assert_eq!(
        printed.last().map(String::as_str),
        Some("holder-mutants: signal: 3 mutants: caught 1, suite 1, missed 1")
    );
    // The chaos tests ran only on the two the holder's tests missed, after the unmutated run.
    let log = fx.stub_log();
    let runs: Vec<&str> = log.lines().filter(|l| l.starts_with("RUN: ")).collect();
    let chaos = runs
        .iter()
        .filter(|l| l.contains("package(bazhen-stand-in-daemon)"))
        .count();
    assert_eq!((runs.len(), chaos), (6, 3), "{log}");
    // Each run under a mutant ends at its first failure; the unmutated one runs every test.
    let profiles: Vec<&str> = log
        .lines()
        .filter_map(|l| l.strip_prefix("PROFILE: "))
        .collect();
    assert_eq!(
        profiles,
        [
            "fail-fast = false",
            "fail-fast = true",
            "fail-fast = true",
            "fail-fast = true",
            "fail-fast = true",
            "fail-fast = true"
        ],
        "{log}"
    );
    assert_eq!(
        fs::read_to_string(fx.repo.join(CHILD))?,
        format!("{CHILD_RS}{UNCOMMITTED}")
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_before_it_runs_a_test_when_an_equivalent_moved_and_before_a_mutant_when_unmutated_tests_fail()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fx = Fx::new()?;
    holder_tree(&fx)?;
    let moved = Equivalent {
        on: Some("    3"),
        ..EQUIVALENT
    };
    let refused = swept(&fx, Group::Signal, &[moved], &[])?;
    assert!(
        matches!(&refused, Err(Unjudged::Refused(why)) if why.contains("takes 0 mutants, not the 1")),
        "{refused:?}"
    );
    assert!(!fx.stub_log().contains("RUN: "), "{}", fx.stub_log());

    // As a test of the holder fails on the tree as it is.
    write(&fx.repo, "kills.txt", &lines(&["ends|kills"]))?;
    let refused = swept(&fx, Group::Signal, &[EQUIVALENT], &[])?;
    assert!(
        matches!(&refused, Err(Unjudged::Refused(why)) if why.contains("fail unmutated")),
        "{refused:?}"
    );
    assert_eq!(
        fx.stub_log()
            .lines()
            .filter(|l| l.starts_with("RUN: "))
            .count(),
        1
    );
    assert_eq!(
        fs::read_to_string(fx.repo.join(CHILD))?,
        format!("{CHILD_RS}{UNCOMMITTED}")
    );
    Ok(())
}
