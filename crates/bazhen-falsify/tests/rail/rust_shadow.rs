//! The Rust half's cases of a new test that reads the protocol's shadow, which only
//! `make rust-schema-check` writes: it writes HEAD's once, before the unmutated run, when a crate
//! the new tests build with names the shadow. The fixture's Makefile writes the shadow from the
//! library as the tree has it, and the stub nextest's test fails where there is none.

use crate::fixture::{ASSERTION, Fx, LIB, Result, lines, mutant_of_b, with_fixture};

const ZERO: &str = "replace b -> u8 with 0";
const READS: &str = "tests::reads_the_corpus";
/// A source that names the shadow, as the daemon's test support names its corpus.
const NAMES_SHADOW: &str = "pub const CORPUS: &str = \"target/protocol-shadow/corpus.json\";\n";
/// The shadow as HEAD's library writes it, which no mutant of `b` leaves.
const HEAD_SHADOW: &str = "SHADOW READ: SCHEMA FROM: fn a() -> u8 {     1 } fn b() -> u8 {     2 }";

/// As the repository's own does, through `cargo xtask schema --check`: writes the shadow from the
/// library, or with `STUB_FAIL_SCHEMA` fails before it writes anything.
fn makefile() -> String {
    lines(&[
        "rust-schema-check:",
        "\techo \"SCHEMA IN $$(pwd)\" >> \"$$STUB_LOG\"",
        "\tif [ -n \"$${STUB_FAIL_SCHEMA:-}\" ]; then i=1; while [ $$i -le 25 ]; do \
         echo \"schema line $$i\" >&2; i=$$((i + 1)); done; exit 1; fi",
        "\tmkdir -p target/protocol-shadow",
        "\t{ printf 'SCHEMA FROM: '; cat crates/x/src/lib.rs; } > target/protocol-shadow/corpus.json",
    ])
}

/// A report of `hook`, the library's crate the new test is in, and `other`, which depends on it.
fn hook_and_other() -> String {
    let id = |name: &str| format!("path+file:///w/crates/{name}#0.1.0");
    serde_json::json!({
        "packages": [
            { "id": id("hook"), "name": "hook", "targets": [],
              "manifest_path": "@PWD@/crates/x/Cargo.toml" },
            { "id": id("other"), "name": "other", "targets": [],
              "manifest_path": "@PWD@/crates/other/Cargo.toml" },
        ],
        "workspace_members": [id("hook"), id("other")],
        "resolve": { "nodes": [
            { "id": id("hook"), "deps": [] },
            { "id": id("other"), "deps": [{ "name": "hook", "pkg": id("hook"),
              "dep_kinds": [{ "kind": null, "target": null }] }] },
        ], "root": null },
    })
    .to_string()
}

/// main with the Makefile, then a branch adding `b` and a test of it that reads the shadow, a
/// mutant of `b` failing that test, and a source naming the shadow at `names_at`.
fn shadow_branch(fx: &mut Fx, names_at: &str) -> Result<()> {
    let repo = fx.repo.clone();
    crate::fixture::write(&repo, "Makefile", &makefile())?;
    fx.git(&repo, &["add", "Makefile"])?;
    fx.git(&repo, &["commit", "--quiet", "-m", "build: schema"])?;
    let metadata = hook_and_other();
    let killing = format!("MUTATED|{READS}|{ASSERTION}");
    fx.mutated_branch(
        &[READS],
        &[mutant_of_b(ZERO)],
        &[&killing],
        &[(names_at, NAMES_SHADOW), ("metadata.json", &metadata)],
    )
}

/// Each line the Makefile logged writing the shadow in one of falsify's worktrees.
fn written_in_worktrees(fx: &Fx, log: &str) -> usize {
    let worktrees = format!("SCHEMA IN {}/bz-falsify-", fx.tmp.display());
    log.lines().filter(|l| l.starts_with(&worktrees)).count()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn writes_head_s_shadow_once_before_the_unmutated_run_when_the_test_s_crates_name_it() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        shadow_branch(fx, "crates/x/src/corpus.rs")?;
        let result = fx.against_base(&[("STUB_READS_SHADOW", READS)])?;
        let log = fx.stub_log();
        let reads: Vec<&str> = log
            .lines()
            .filter(|l| l.starts_with("SHADOW READ: "))
            .collect();
        assert_eq!(
            (
                result.status,
                result
                    .output
                    .contains(&format!("KILLED   hook › {READS} (by {LIB}:5:5: {ZERO})")),
                written_in_worktrees(fx, &log),
                log.find("SCHEMA IN") < log.find("RUN: "),
                reads.len() > 1 && reads.iter().all(|r| r.starts_with(HEAD_SHADOW)),
            ),
            (Some(0), true, 1, true, true),
            "{}\n{log}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn writes_no_shadow_when_only_a_crate_the_test_doesn_t_build_names_it() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        shadow_branch(fx, "crates/other/src/corpus.rs")?;
        let result = fx.against_base(&[("STUB_READS_SHADOW", READS)])?;
        let log = fx.stub_log();
        assert_eq!(
            (
                result.status,
                result
                    .output
                    .contains(&format!("hook › {READS} fails unmutated")),
                log.contains("SCHEMA IN"),
            ),
            (Some(1), true, false),
            "{}\n{log}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_with_the_end_of_what_it_said_when_the_shadow_won_t_write() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        shadow_branch(fx, "crates/x/src/corpus.rs")?;
        let result = fx.against_base(&[("STUB_READS_SHADOW", READS), ("STUB_FAIL_SCHEMA", "1")])?;
        let log = fx.stub_log();
        assert_eq!(
            (
                result.status,
                result.output.contains(
                    "`make rust-schema-check` failed where the Rust tests run, so it couldn't \
                     write HEAD's protocol shadow"
                ),
                result.output.contains("  schema line 25"),
                result.output.contains("KILLED"),
                log.contains("RUN: "),
                fx.leftovers()?,
            ),
            (Some(1), true, true, false, false, Vec::<String>::new()),
            "{}\n{log}",
            result.output
        );
        Ok(())
    })
}
