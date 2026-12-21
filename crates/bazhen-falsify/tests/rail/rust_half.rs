//! The Rust half: a branch that adds Rust tests, one of a tree that already has Rust, and the
//! judging of new Rust tests by mutating the change.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::time::Duration;

use bazhen_falsify::ledger::{Half, Ledger, gather};
use bazhen_falsify::rust_half::{Judgement, Outcome};
use bazhen_falsify::shard::Shard;
use bazhen_test_signal::{Signal, signal, signal_group};
use serde_json::json;

use crate::fixture::{
    ASSERTION, CONTROL, Fx, IN_PRODUCT, IN_UNCHANGED_PRODUCT, LIB, Result, lib_after, mutant_of_b,
    mutant_of_b_as, stops_within, unplaced, with_fixture, write,
};

const ZERO: &str = "replace b -> u8 with 0";

/// A kill of `test` by the mutant that holds `marker`, failing at `at`.
fn kill(marker: &str, test: &str, at: &str) -> String {
    format!("{marker}|{test}|{at}")
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lists_no_rust_tests_on_a_branch_that_changes_no_rust() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let result = fx.against_base(&[])?;
        let listed = fx.stub_log().contains("NEXTEST:");
        assert_eq!(
            (result.status, listed),
            (Some(0), false),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_on_a_new_rust_test_until_a_trailer_names_it_by_its_full_path() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.add_rust_tests(&["tests::reads_a_frame"])?;
        let before = fx.against_base(&[])?;
        fx.commit(&[
            "--allow-empty",
            "-m",
            "test: x",
            "-m",
            "Control: reads_a_frame: x -> y",
        ])?;
        let bare_name = fx.against_base(&[])?.status;
        // In place of the bare name, which the rail would still take for a line naming no test.
        fx.commit(&[
            "--amend",
            "--allow-empty",
            "-m",
            "test: x",
            "-m",
            "Control: tests::reads_a_frame: x -> y",
        ])?;
        let named = fx.against_base(&[])?;
        // The rail takes the line only with a break that fails it.
        assert_eq!(
            (
                before.status,
                before.output.contains("Control: tests::reads_a_frame:"),
                bare_name,
                named.status,
                named.output.contains("holds no ```diff block"),
            ),
            (Some(1), true, Some(1), Some(1), true),
            "{}",
            named.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_and_leaves_nothing_behind_when_nextest_cant_list_the_tests() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.add_rust_tests(&["tests::reads_a_frame"])?;
        let result = fx.against_base(&[("STUB_NEXTEST_FAIL", "1")])?;
        assert_eq!(
            (
                result.status,
                result.output.contains("nextest list` failed at HEAD"),
                fx.leftovers()?
            ),
            (Some(1), true, vec![]),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lists_nothing_for_a_branch_of_a_rust_tree_that_changes_no_rust() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.rust_on_main(&["tests::kept"], &[])?;
        let result = fx.against_base(&[])?;
        let listed = fx.stub_log().contains("NEXTEST:");
        assert_eq!(
            (result.status, listed),
            (Some(0), false),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lists_the_base_and_head_and_asks_a_control_only_for_the_test_head_adds() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.rust_on_main(&["tests::kept"], &[])?;
        let linked = fx.linked.clone();
        write(&linked, "rust-tests.txt", "tests::kept\ntests::added\n")?;
        write(&linked, LIB, "// a test\n")?;
        fx.git(&linked, &["add", "rust-tests.txt", LIB])?;
        fx.commit(&["-m", "test: rust", "-m", CONTROL])?;
        let result = fx.against_base(&[])?;
        let listings = fx
            .stub_log()
            .lines()
            .filter(|l| l.starts_with("NEXTEST: nextest list ") && l.contains("--all-features"))
            .count();
        assert_eq!(
            (
                result.status,
                result.output.contains("Control: tests::added:"),
                result.output.contains("Control: tests::kept:"),
                listings
            ),
            (Some(1), true, false, 2),
            "{}",
            result.output
        );
        Ok(())
    })
}

/// A crate's manifest, naming its package and any more lines.
fn manifest(package: &str, more: &str) -> String {
    format!("[package]\nname = \"{package}\"\n{more}")
}

const TWO_TESTS: &str = "#[test]\nfn reordered_one() {}\n#[test]\nfn reordered_two() {}\n";
const TWO_TESTS_SWAPPED: &str = "#[test]\nfn reordered_two() {}\n#[test]\nfn reordered_one() {}\n";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_a_target_moved_unchanged_as_the_bases_but_one_reordered_or_declared_anew_as_new()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let (a, c, d, g) = (
            manifest("a", ""),
            manifest("c", ""),
            manifest("d", ""),
            manifest("g", ""),
        );
        fx.rust_on_main(
            &["tests::kept"],
            &[
                ("crates/a/Cargo.toml", &a),
                ("crates/a/tests/moved.rs", "#[test]\nfn moved_case() {}\n"),
                ("crates/c/Cargo.toml", &c),
                ("crates/c/tests/reordered.rs", TWO_TESTS),
                ("crates/d/Cargo.toml", &d),
                ("crates/d/tests/listed.rs", "#[test]\nfn listed_case() {}\n"),
                ("crates/g/Cargo.toml", &g),
                ("crates/g/tests/api/main.rs", "#[test]\nfn api_case() {}\n"),
                ("crates/g/tests/api/package.json", "{\"private\": true}\n"),
                (
                    "target-tests.txt",
                    "a moved moved_case\nc reordered reordered_one\nc reordered reordered_two\n\
                     d listed listed_case\ng api api_case\n",
                ),
            ],
        )?;
        let linked = fx.linked.clone();
        for (from, to) in [
            ("crates/a/tests/moved.rs", "crates/b/tests/moved.rs"),
            ("crates/c/tests/reordered.rs", "crates/e/tests/reordered.rs"),
            ("crates/d/tests/listed.rs", "crates/f/tests/listed.rs"),
            ("crates/g/tests/api/main.rs", "crates/h/tests/api/main.rs"),
            (
                "crates/g/tests/api/package.json",
                "crates/h/tests/api/package.json",
            ),
        ] {
            fs::create_dir_all(linked.join(to).with_file_name(""))?;
            fx.git(&linked, &["mv", from, to])?;
        }
        write(&linked, "crates/e/tests/reordered.rs", TWO_TESTS_SWAPPED)?;
        write(&linked, "crates/b/Cargo.toml", &manifest("b", ""))?;
        write(&linked, "crates/e/Cargo.toml", &manifest("e", ""))?;
        write(&linked, "crates/h/Cargo.toml", &manifest("h", ""))?;
        let declared = "\n[[test]]\nname = \"listed\"\npath = \"tests/listed.rs\"\n";
        write(&linked, "crates/f/Cargo.toml", &manifest("f", declared))?;
        write(
            &linked,
            "target-tests.txt",
            "b moved moved_case\ne reordered reordered_one\ne reordered reordered_two\n\
             f listed listed_case\nh api api_case\n",
        )?;
        write(&linked, LIB, "// a test\n")?;
        fx.git(
            &linked,
            &[
                "add",
                "crates/b/Cargo.toml",
                "crates/e/Cargo.toml",
                "crates/e/tests/reordered.rs",
                "crates/f/Cargo.toml",
                "crates/h/Cargo.toml",
                "target-tests.txt",
                LIB,
            ],
        )?;
        fx.commit(&["-m", "test: move four targets", "-m", CONTROL])?;
        let result = fx.against_base(&[])?;
        let asked = |name: &str| result.output.contains(&format!("Control: {name}:"));
        assert_eq!(
            (
                result.status,
                asked("moved_case"),
                asked("reordered_one"),
                asked("reordered_two"),
                asked("listed_case"),
                asked("api_case"),
                result.output.contains(
                    "b::moved is a::moved moved unchanged: 1 Rust test the base has, not new"
                ),
                result.output.contains(
                    "h::api is g::api moved unchanged: 1 Rust test the base has, not new"
                ),
            ),
            (Some(1), false, true, true, true, false, true, true),
            "{}",
            result.output
        );
        Ok(())
    })
}

/// How many times falsify had nextest list the workspace's tests.
fn listings(log: &str) -> usize {
    log.lines()
        .filter(|l| l.starts_with("NEXTEST: nextest list ") && l.contains("--all-features"))
        .count()
}

/// Gives main a commit whose tests don't list: those of `names`, and `tests::<name>`, which it
/// adds with its `fn`.
fn broken_main(fx: &mut crate::fixture::Fx, names: &[String], name: &str) -> Result<()> {
    let added = format!("tests::{name}");
    let all: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .chain([added.as_str()])
        .collect();
    let source = format!("#[test]\nfn {name}() {{}}\n");
    fx.rust_on_main(
        &all,
        &[
            ("nextest-fails", ""),
            (&format!("tests/{name}.rs"), &source),
        ],
    )
}

/// A `cargo metadata` report of `hook`, a library, and `x`, whose one target of tests is `port`.
fn hook_and_x() -> String {
    serde_json::json!({
        "packages": [
            { "name": "hook", "manifest_path": "@PWD@/crates/hook/Cargo.toml",
              "targets": [{ "name": "hook", "kind": ["lib"], "test": true }] },
            { "name": "x", "manifest_path": "@PWD@/crates/x/Cargo.toml",
              "targets": [{ "name": "port", "kind": ["test"], "test": true }] },
        ],
    })
    .to_string()
}

const PORT: &str = "crates/x/tests/port.rs";

/// Gives main a commit that lists: `hook`'s tests `hook_tests`, `x`'s `port` target's `port_tests`,
/// and `port`, its source; then, with `broken`, one in which `port` doesn't compile, with
/// `hook_tests_after`, `port_tests_after` and `port_after`. The commit before the broken one.
fn port_breaks(
    fx: &mut crate::fixture::Fx,
    (hook_tests, port_tests, port): (&[&str], &str, &str),
    (hook_tests_after, port_tests_after, port_after): (&[&str], &str, &str),
    hook_after: &[(&str, &str)],
) -> Result<String> {
    let metadata = hook_and_x();
    let manifest = "[package]\nname = \"x\"\n";
    fx.rust_on_main(
        hook_tests,
        &[
            ("metadata.json", &metadata),
            ("crates/x/Cargo.toml", manifest),
            ("crates/hook/Cargo.toml", "[package]\nname = \"hook\"\n"),
            ("port-tests.txt", port_tests),
            (PORT, port),
        ],
    )?;
    let listed_at = fx.base.clone();
    let mut extra = vec![
        ("nextest-breaks", "x test port\n"),
        ("port-tests.txt", port_tests_after),
        (PORT, port_after),
    ];
    extra.extend(hook_after);
    fx.rust_on_main(hook_tests_after, &extra)?;
    Ok(listed_at)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lists_only_the_target_that_doesnt_compile_back_and_judges_each_test_the_base_doesnt_list()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        // main's broken commit adds port_b, and `fn`s named as the branch's tests, which telling
        // tests by name would take for main's: none of them is.
        let listed_at = port_breaks(
            fx,
            (
                &["tests::kept", "old::moved", "tests::back"],
                "port_a\n",
                "fn port_a() {}\n",
            ),
            (
                &["tests::kept", "old::moved"],
                "port_a\nport_b\n",
                "fn port_a() {}\nfn port_b() {}\nfn moved() {}\nfn turned_on() {}\nfn back() {}\n",
            ),
            &[
                ("crates/hook/src/old.rs", "fn moved() {}\n"),
                ("crates/hook/src/on.rs", "fn turned_on() {}\n"),
                ("crates/hook/src/lib.rs", "mod old;\n"),
            ],
        )?;
        let linked = fx.linked.clone();
        fx.git(&linked, &["rm", "--quiet", "nextest-breaks"])?;
        // A pure rename, a `mod` that turns on a file main has, and a test main took away.
        fx.git(
            &linked,
            &["mv", "crates/hook/src/old.rs", "crates/hook/src/new.rs"],
        )?;
        write(
            &linked,
            "crates/hook/src/lib.rs",
            "mod new;\nmod on;\n#[test]\nfn back() {}\n",
        )?;
        write(
            &linked,
            "rust-tests.txt",
            "tests::kept\nnew::moved\non::turned_on\ntests::back\n",
        )?;
        fx.git(
            &linked,
            &["add", "rust-tests.txt", "crates/hook/src/lib.rs"],
        )?;
        fx.commit(&["-m", "build: fix", "-m", CONTROL])?;
        let result = fx.against_base(&[])?;
        let short = |commit: &str| commit.get(..12).unwrap_or(commit).to_owned();
        let asked = |test: &str| result.output.contains(&format!("Control: {test}:"));
        assert_eq!(
            (
                result.status,
                result.output.contains(&format!(
                    "falsify: `x` (test \"port\") doesn't compile at the base, {}, so its tests \
                     are listed at {}, 1 commit back",
                    short(&fx.base),
                    short(&listed_at)
                )),
                ["new::moved", "on::turned_on", "tests::back", "port_b"].map(asked),
                ["tests::kept", "port_a"].map(asked),
                listings(&fx.stub_log()),
                fx.leftovers()?
            ),
            (Some(1), true, [true; 4], [false; 2], 4, vec![]),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_and_leaves_nothing_behind_when_the_commits_since_the_ancestor_delete_a_fn_there()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let listed_at = port_breaks(
            fx,
            (
                &["tests::kept"],
                "port_a\ngone\n",
                "fn port_a() {}\nfn gone() {}\n",
            ),
            (&["tests::kept"], "port_a\n", "fn port_a() {}\n"),
            &[],
        )?;
        let linked = fx.linked.clone();
        fx.git(&linked, &["rm", "--quiet", "nextest-breaks"])?;
        write(&linked, "port-tests.txt", "port_a\ngone\n")?;
        write(&linked, PORT, "fn port_a() {}\nfn gone() {}\n")?;
        fx.git(&linked, &["add", "port-tests.txt", PORT])?;
        fx.commit(&["-m", "build: fix", "-m", CONTROL])?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                result.output.contains(&format!(
                    "as `x` (test \"port\") doesn't compile, and the commits since {} delete a \
                     `fn`, a `mod` or a test attribute in its package",
                    listed_at.get(..12).unwrap_or_default()
                )),
                listings(&fx.stub_log()),
                fx.leftovers()?
            ),
            (Some(1), true, 3, vec![]),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_and_leaves_nothing_behind_when_no_ancestor_within_three_compiles_the_target() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        port_breaks(
            fx,
            (&["tests::kept"], "port_a\n", "fn port_a() {}\n"),
            (&["tests::kept"], "port_a\n", "fn port_a() {}\n"),
            &[],
        )?;
        let oldest = fx.base.clone();
        let mut source = vec!["fn port_a() {}".to_owned()];
        for name in ["one", "two", "three"] {
            source.push(format!("fn {name}() {{}}"));
            fx.rust_on_main(&["tests::kept"], &[(PORT, &(source.join("\n") + "\n"))])?;
        }
        let linked = fx.linked.clone();
        fx.git(&linked, &["rm", "--quiet", "nextest-breaks"])?;
        write(&linked, LIB, "// a change\n")?;
        fx.git(&linked, &["add", LIB])?;
        fx.commit(&["-m", "build: fix", "-m", CONTROL])?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                result.output.contains(&format!(
                    "failed at the base, {}, nor at the 3 commits before it, back to {}",
                    fx.base.get(..12).unwrap_or_default(),
                    oldest.get(..12).unwrap_or_default()
                )),
                listings(&fx.stub_log()),
                fx.leftovers()?
            ),
            (Some(1), true, 6, vec![]),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_and_looks_no_further_back_when_what_the_bases_listing_said_names_no_target() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.rust_on_main(&["tests::kept"], &[])?;
        broken_main(fx, &["tests::kept".to_owned()], "counts_six")?;
        let linked = fx.linked.clone();
        fx.git(&linked, &["rm", "--quiet", "nextest-fails"])?;
        write(&linked, LIB, "// a change\n")?;
        fx.git(&linked, &["add", LIB])?;
        fx.commit(&["-m", "build: fix", "-m", CONTROL])?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                result.output.contains(&format!(
                    "failed at the base, {}, so the tests the branch adds can't be told",
                    fx.base.get(..12).unwrap_or_default()
                )),
                listings(&fx.stub_log()),
                fx.leftovers()?
            ),
            (Some(1), true, 2, vec![]),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn looks_no_further_back_than_the_base_when_head_doesnt_list_either() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.rust_on_main(&["tests::kept"], &[])?;
        broken_main(fx, &["tests::kept".to_owned()], "counts_six")?;
        let linked = fx.linked.clone();
        write(&linked, LIB, "// a change\n")?;
        fx.git(&linked, &["add", LIB])?;
        fx.commit(&["-m", "build: x", "-m", CONTROL])?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                result.output.contains("nextest list` failed at HEAD"),
                listings(&fx.stub_log()),
                fx.leftovers()?
            ),
            (Some(1), true, 2, vec![]),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn needs_no_trailer_for_a_test_a_mutant_fails_on_its_assertion_and_names_the_mutant() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[&killing], &[])?;
        let result = fx.against_base(&[])?;
        let log = fx.stub_log();
        let first_run = log.find("RUN: ");
        assert_eq!(
            (
                result.status,
                result.output.contains(&format!(
                    "KILLED   hook › tests::b_is_two (by {LIB}:5:5: {ZERO})"
                )),
                log.contains("RUN: fn a() -> u8 {     1 } fn b() -> u8 {     0 /*"),
                log.find("RUN: fn a() -> u8 {     1 } fn b() -> u8 {     2"),
                log.contains("test(=tests::kept)"),
            ),
            (Some(0), true, true, first_run, false),
            "{}",
            result.output
        );
        let linked = fx.linked.clone();
        let status = fx.git(&linked, &["status", "--porcelain"])?;
        assert_eq!((status, fx.leftovers()?), (String::new(), vec![]));
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_the_callers_rust_backtrace_out_of_the_run_whose_frames_would_read_as_a_crash() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[&killing], &[])?;
        let result = fx.against_base(&[("RUST_BACKTRACE", "1")])?;
        assert_eq!(
            (
                result.status,
                result.output.contains("KILLED   hook › tests::b_is_two")
            ),
            (Some(0), true),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn still_asks_a_trailer_naming_a_test_no_mutant_fails() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        let tests = ["tests::b_is_two", "tests::weak"];
        fx.mutated_branch(&tests, &[mutant_of_b(ZERO)], &[&killing], &[])?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                result.output.contains("Control: tests::weak:"),
                result.output.contains("Control: tests::b_is_two:")
            ),
            (Some(1), true, false),
            "{}",
            result.output
        );
        Ok(())
    })
}

/// A case whose only new test fails under the mutant at `at`, which isn't the test's own line.
fn doesnt_count_a_panic_at(at: &str) -> Result<()> {
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", at);
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[&killing], &[])?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                result.output.contains(
                    "tests::b_is_two (Rust: no mutant of the change failed it on an assertion"
                ),
                fx.runs()
            ),
            (Some(1), true, 2),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn doesnt_count_a_failure_whose_panic_is_in_product_code() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    doesnt_count_a_panic_at(IN_PRODUCT)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn doesnt_count_a_panic_in_product_code_the_branch_didnt_change() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    doesnt_count_a_panic_at(IN_UNCHANGED_PRODUCT)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn doesnt_credit_a_test_that_fails_from_what_an_earlier_run_left_mutant_or_not() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    // Like `File::create_new(temp_dir().join(..)).unwrap()`: it passes once, then fails on its
    // own leftover, asserting nothing about the code.
    with_fixture(|fx| {
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[], &[])?;
        let result = fx.against_base(&[("STUB_LEFTOVER", "1")])?;
        assert_eq!(
            (
                result.status,
                result.output.contains("Control: tests::b_is_two:"),
                fx.runs()
            ),
            (Some(1), true, 4),
            "{}",
            result.output
        );
        Ok(())
    })
}

/// Whether `text` is a whole number, then `tail`, then anything.
fn number_then(text: &str, tail: &str) -> bool {
    let digits = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    digits > 0
        && text
            .get(digits..)
            .is_some_and(|rest| rest.starts_with(tail))
}

/// Whether a line of `output` is `start`, a whole number, then `tail`.
fn has_progress(output: &str, start: &str, tail: &str) -> bool {
    output.lines().any(|l| {
        l.strip_prefix(start)
            .is_some_and(|rest| number_then(rest, tail))
    })
}

/// A progress line's time, ` in <n> s`, is followed by `tail`.
fn timed(line: &str, tail: &str) -> bool {
    line.split_once(" in ")
        .is_some_and(|(_, rest)| number_then(rest, tail))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_a_mutants_run_timed_out_and_judges_the_test_by_the_others() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[], &[])?;
        let result = fx.against_base(&[("STUB_HANG", "1"), ("FALSIFY_RUST_TIMEOUT_MS", "2000")])?;
        let progress = result
            .output
            .lines()
            .any(|l| l.starts_with("falsify: mutant 1 of ") && timed(l, " s (timed out): "));
        assert_eq!(
            (
                result.status,
                result.output.contains(&format!(
                    "INVALID  mutant {LIB}:5:5: {ZERO} (its run timed out after 2 s)"
                )),
                result.output.contains("Control: tests::b_is_two:"),
                result.output.contains(
                    "tests::b_is_two (Rust: no mutant of the change failed it on an assertion, and \
                     the runs of 1 mutant hit their 2 s limit;"
                ),
                progress
            ),
            (Some(1), true, true, true, true),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_as_it_goes_that_a_mutants_run_had_a_test_process_killed_at_the_memory_cap() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[], &[])?;
        let result = fx.against_base(&[("STUB_MEMORY_KILL", "1")])?;
        let progress: Vec<&str> = result
            .output
            .lines()
            .filter(|l| l.starts_with("falsify: mutant 1 of "))
            .collect();
        assert!(
            progress.len() == 1
                && progress.iter().all(|l| {
                    timed(l, " s (memory-killed): ") && l.ends_with(&format!("{LIB}:5:5: {ZERO}"))
                }),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_the_unmutated_run_timed_out_rather_than_that_the_test_fails() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[], &[])?;
        let result = fx.against_base(&[
            ("STUB_HANG_UNMUTATED", "1"),
            ("FALSIFY_RUST_TIMEOUT_MS", "2000"),
        ])?;
        assert_eq!(
            (
                result.status,
                result
                    .output
                    .contains("tests::b_is_two (Rust: the unmutated run timed out after 6 s")
            ),
            (Some(1), true),
            "{}",
            result.output
        );
        Ok(())
    })
}

/// The profile each nextest run was given, its lines joined by spaces, in the order they ran.
fn profiles(log: &str) -> Vec<&str> {
    log.lines()
        .filter_map(|l| l.strip_prefix("PROFILE: "))
        .collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_each_test_120_s_unmutated_and_four_times_its_unmutated_time_under_a_mutant() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[], &[])?;
        let result = fx.against_base(&[
            ("STUB_TOOK_TEST", "tests::b_is_two"),
            ("STUB_TOOK", "12.25"),
        ])?;
        let log = fx.stub_log();
        assert_eq!(
            profiles(&log),
            [
                "[profile.falsify] slow-timeout = { period = \"120s\", terminate-after = 1 } \
                 fail-fast = false ",
                "[profile.falsify] slow-timeout = { period = \"10s\", terminate-after = 1 } \
                 fail-fast = false  [[profile.falsify.overrides]] \
                 filter = '(binary_id(/^hook(::bin\\/.*)?$/) & test(=tests::b_is_two))' \
                 slow-timeout = { period = \"49s\", terminate-after = 1 } ",
            ],
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_no_mutant_past_its_deadline_but_counts_the_one_that_started_before() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("ZERO", "tests::t1", ASSERTION);
        let mutants = [
            mutant_of_b_as(ZERO, "    2", "    0 /* ZERO */"),
            mutant_of_b_as("replace b -> u8 with 1", "    2", "    1 /* ONE */"),
        ];
        fx.mutated_branch(&["tests::t1", "tests::t2"], &mutants, &[&killing], &[])?;
        let deadline = Duration::from_mins(1);
        // Before the deadline when the first mutant starts, and past it at every look after.
        let looks = Cell::new(0_u32);
        let clock = || {
            looks.set(looks.get() + 1);
            if looks.get() == 1 {
                Duration::ZERO
            } else {
                deadline
            }
        };
        let judgement = fx.judge_within(100, deadline, &clock)?;
        assert_eq!(
            (judgement.ran, judgement.total, notes(&judgement), fx.runs()),
            (
                1,
                2,
                vec![
                    format!(" (by {LIB}:5:5: {ZERO})").as_str(),
                    " (Rust: no mutant failed it on an assertion before the Rust half's 1 min \
                     deadline, after 1 of the change's 2 mutants; needs a control)"
                ],
                4
            ),
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_no_mutant_when_the_deadline_passed_before_the_first() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("ZERO", "tests::t1", ASSERTION);
        fx.mutated_branch(&["tests::t1"], &[mutant_of_b(ZERO)], &[&killing], &[])?;
        let judgement = fx.judge_within(100, Duration::ZERO, &|| Duration::ZERO)?;
        assert_eq!(
            (judgement.ran, notes(&judgement), fx.runs()),
            (
                0,
                vec![
                    " (Rust: no mutant failed it on an assertion before the Rust half's 0 s \
                     deadline, after 0 of the change's 1 mutant; needs a control)"
                ],
                1
            ),
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn doesnt_credit_a_test_that_fails_under_a_mutant_only_once() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[&killing], &[])?;
        let result = fx.against_base(&[("STUB_FLAKY", "1")])?;
        assert_eq!(
            (
                result.status,
                result.output.contains("Control: tests::b_is_two:"),
                fx.runs()
            ),
            (Some(1), true, 3),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn credits_each_test_to_the_first_mutant_that_fails_it_and_stops_running_it() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let kills = [
            kill("ZERO", "tests::t1", ASSERTION),
            kill("ONE", "tests::t1", ASSERTION),
            kill("ONE", "tests::t2", ASSERTION),
        ];
        let kills: Vec<&str> = kills.iter().map(String::as_str).collect();
        let mutants = [
            mutant_of_b_as(ZERO, "    2", "    0 /* ZERO */"),
            mutant_of_b_as("replace b -> u8 with 1", "    2", "    1 /* ONE */"),
        ];
        fx.mutated_branch(&["tests::t1", "tests::t2"], &mutants, &kills, &[])?;
        let result = fx.against_base(&[])?;
        let runs_of_t1 = fx
            .stub_log()
            .lines()
            .filter(|l| l.starts_with("NEXTEST: nextest run ") && l.contains("test(=tests::t1)"))
            .count();
        assert_eq!(
            (
                result.status,
                result
                    .output
                    .contains(&format!("tests::t1 (by {LIB}:5:5: {ZERO})")),
                result
                    .output
                    .contains(&format!("tests::t2 (by {LIB}:5:5: replace b -> u8 with 1)")),
                runs_of_t1
            ),
            (Some(0), true, true, 4),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn doesnt_judge_a_test_whose_name_cant_be_selected_alone() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.mutated_branch(&["tests::case(1)"], &[mutant_of_b(ZERO)], &[], &[])?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                result
                    .output
                    .contains("tests::case(1) (Rust: its name can't be selected to run alone")
            ),
            (Some(1), true),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn doesnt_judge_two_new_tests_that_share_a_name_in_their_crate() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::dup", ASSERTION);
        let bin = [("bin-tests.txt", "tests::dup\n")];
        fx.mutated_branch(&["tests::dup"], &[mutant_of_b(ZERO)], &[&killing], &bin)?;
        let result = fx.against_base(&[])?;
        let shared = result
            .output
            .matches("tests::dup (Rust: another new test in its crate has that name")
            .count();
        assert_eq!((result.status, shared), (Some(1), 2), "{}", result.output);
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn doesnt_judge_a_new_test_named_as_one_the_base_has_elsewhere_in_its_crate() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::kept", ASSERTION);
        let bin = [("bin-tests.txt", "tests::kept\n")];
        fx.mutated_branch(&[], &[mutant_of_b(ZERO)], &[&killing], &bin)?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                result
                    .output
                    .contains("tests::kept (Rust: the base has a test of that name in its crate")
            ),
            (Some(1), true),
            "{}",
            result.output
        );
        Ok(())
    })
}

/// A case with a cargo config in `dir`, relative to the fixture's root, that sets `[env]`.
/// falsify's run of a branch that adds `tests::left_out`, which a mutant kills, with the stub's
/// default filter leaving out the names `filtered` gives, as `(file, names)`.
fn left_out_by(filtered: Option<(&str, &str)>) -> Result<(Option<i32>, String, bool)> {
    let mut ran = None;
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::left_out", ASSERTION);
        let extra: Vec<(&str, &str)> = filtered.into_iter().collect();
        fx.mutated_branch(
            &["tests::left_out"],
            &[mutant_of_b(ZERO)],
            &[&killing],
            &extra,
        )?;
        let result = fx.against_base(&[])?;
        let selected = fx.stub_log().contains("test(=tests::left_out)");
        ran = Some((result.status, result.output, selected));
        Ok(())
    })?;
    Ok(ran.ok_or("the fixture didn't run falsify")?)
}

const SKIPPED: &str = "SKIPPED  hook › tests::left_out (Rust: nextest's default filter leaves it \
                       out, so falsify doesn't run it)";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn skips_a_new_test_the_default_filter_leaves_out_rather_than_run_or_judge_it() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let (status, output, selected) =
        left_out_by(Some(("left-out-tests.txt", "tests::left_out\n")))?;
    assert_eq!(
        (
            status,
            output.contains(SKIPPED),
            output.matches("hook › tests::left_out").count(),
            selected
        ),
        (Some(0), true, 1, false),
        "{output}"
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn skips_an_ignored_new_test_the_default_filter_leaves_out_too() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let (status, output, selected) =
        left_out_by(Some(("ignored-left-out-tests.txt", "tests::left_out\n")))?;
    assert_eq!(
        (status, output.contains(SKIPPED), selected),
        (Some(0), true, false),
        "{output}"
    );
    Ok(())
}

/// Control for the two above: the same branch with the test in the default filter is run and
/// judged, so the fixture can run it.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_and_judges_the_same_new_test_when_the_default_filter_keeps_it() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let (status, output, selected) = left_out_by(None)?;
    assert_eq!(
        (
            status,
            output.contains("KILLED   hook › tests::left_out"),
            output.contains("SKIPPED"),
            selected
        ),
        (Some(0), true, false, true),
        "{output}"
    );
    Ok(())
}

fn refuses_a_cargo_config_in(dir: &str) -> Result<()> {
    with_fixture(|fx| {
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[], &[])?;
        let config = fx.root.join(dir).join("config.toml");
        write(
            &fx.root,
            &format!("{dir}/config.toml"),
            "[env]\nFALSIFY_FIXTURE = \"1\"\n",
        )?;
        let result = fx.against_base(&[])?;
        let mut tmp = Vec::new();
        for entry in fs::read_dir(&fx.tmp)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if name != ".cargo" {
                tmp.push(name);
            }
        }
        assert_eq!(
            (
                result.status,
                result
                    .output
                    .contains(&format!("{} sets", config.display())),
                fx.stub_log().contains("NEXTEST:"),
                fx.falsify_worktrees()?,
                tmp
            ),
            (Some(1), true, false, vec![], vec![]),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_cargo_config_above_its_worktree_which_could_change_what_the_tests_run() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    refuses_a_cargo_config_in("tmp/.cargo")
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_cargo_config_in_cargo_home_which_could_change_what_the_tests_run() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    refuses_a_cargo_config_in("cargo-home")
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn doesnt_judge_a_test_that_fails_without_a_mutant() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let failing = kill("fn b", "tests::b_is_two", ASSERTION);
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[&failing], &[])?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                result
                    .output
                    .contains("tests::b_is_two (Rust: fails or doesn't run unmutated")
            ),
            (Some(1), true),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_the_end_of_what_a_new_test_that_fails_unmutated_printed() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let failing = kill("fn b", "tests::b_is_two", ASSERTION);
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[&failing], &[])?;
        let result = fx.against_base(&[])?;
        let said = format!(
            "falsify: hook › tests::b_is_two fails unmutated; the end of what it printed:\n  \
             panicked at {ASSERTION}: assertion failed\n"
        );
        assert_eq!(
            (result.status, result.output.contains(&said)),
            (Some(1), true),
            "{}",
            result.output
        );
        Ok(())
    })
}

/// A tree's Node dependencies, as a branch commits them.
const NODE_PROJECT: [(&str, &str); 2] = [
    ("package.json", "{}\n"),
    ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
];
const INSTALL: &str = "pnpm install --frozen-lockfile --ignore-scripts";

/// What the stub pnpm was asked in the folder the Rust tests ran in, and each run of them there,
/// in order.
fn steps_where_the_rust_tests_ran(log: &str) -> Vec<String> {
    let Some(dir) = log.lines().find_map(|l| l.strip_prefix("RUN IN: ")) else {
        return vec![];
    };
    let mut steps = Vec::new();
    let mut asked = None;
    for line in log.lines() {
        if let Some(args) = line.strip_prefix("ARGS: ") {
            asked = Some(args);
        } else if line.strip_prefix("PWD: ") == Some(dir) {
            steps.extend(asked.take().map(|args| format!("pnpm {args}")));
        } else if line.strip_prefix("RUN IN: ") == Some(dir) {
            steps.push("run".to_owned());
        }
    }
    steps
}

/// The steps up to the first run of the Rust tests, and whether there was one.
fn before_the_first_run(steps: &[String]) -> (Vec<String>, bool) {
    (
        steps.iter().take_while(|s| *s != "run").cloned().collect(),
        steps.iter().any(|s| s == "run"),
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn installs_the_node_dependencies_where_the_rust_tests_run_before_it_first_runs_them() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        fx.mutated_branch(
            &["tests::b_is_two"],
            &[mutant_of_b(ZERO)],
            &[&killing],
            &NODE_PROJECT,
        )?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                before_the_first_run(&steps_where_the_rust_tests_ran(&fx.stub_log())),
                result
                    .output
                    .contains("falsify: installed the Rust tests' Node dependencies in "),
                fx.leftovers()?,
            ),
            (
                Some(0),
                (
                    vec![format!("{INSTALL} --offline"), "pnpm rebuild".to_owned()],
                    true
                ),
                true,
                vec![],
            ),
            "{}\nThe stub log:\n{}",
            result.output,
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_how_the_unmutated_run_ended_and_what_it_said_when_it_gave_no_test_result() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[&killing], &[])?;
        let result = fx.against_base(&[("STUB_RUN_FAILS", "1")])?;
        assert_eq!(
            (
                result.status,
                result
                    .output
                    .contains("gave no test result: it exited 1, and the end of what it said was:"),
                result
                    .output
                    .contains("\n  stub nextest: couldn't start the run\n"),
            ),
            (Some(1), true, true),
            "{}\nThe stub log:\n{}",
            result.output,
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_how_a_run_under_a_mutant_ended_and_what_it_said_when_it_gave_no_test_result() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[&killing], &[])?;
        let result = fx.against_base(&[("STUB_MUTATED_RUN_FAILS", "1")])?;
        assert_eq!(
            (
                result.status,
                result.output.contains(&format!(
                    "falsify: the run of the new Rust tests under mutant `{LIB}:5:5: {ZERO}` gave \
                     no test result: it exited 1, and the end of what it said was:\n"
                )),
                result
                    .output
                    .contains("\n  stub nextest: couldn't start the run under the mutant\n"),
            ),
            (Some(1), true, true),
            "{}\nThe stub log:\n{}",
            unplaced(&result.output),
            unplaced(&fx.stub_log())
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_how_the_rerun_with_a_killing_mutant_undone_ended_when_it_gave_no_test_result() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[&killing], &[])?;
        let result = fx.against_base(&[("STUB_UNDONE_RUN_FAILS", "1")])?;
        assert_eq!(
            (
                result.status,
                result.output.contains(&format!(
                    "falsify: the rerun of the new Rust tests with mutant `{LIB}:5:5: {ZERO}` \
                     undone gave no test result: it exited 1, and the end of what it said was:\n"
                )),
                result
                    .output
                    .contains("\n  stub nextest: couldn't start the run with the mutant undone\n"),
            ),
            (Some(1), true, true),
            "{}\nThe stub log:\n{}",
            unplaced(&result.output),
            unplaced(&fx.stub_log())
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn installs_where_the_rust_tests_run_from_the_network_when_it_cant_offline() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        fx.mutated_branch(
            &["tests::b_is_two"],
            &[mutant_of_b(ZERO)],
            &[&killing],
            &NODE_PROJECT,
        )?;
        let result = fx.against_base(&[("STUB_FAIL_OFFLINE", "1")])?;
        assert_eq!(
            (
                result.status,
                before_the_first_run(&steps_where_the_rust_tests_ran(&fx.stub_log())),
            ),
            (
                Some(0),
                (
                    vec![
                        format!("{INSTALL} --offline"),
                        format!("{INSTALL} --prefer-offline"),
                        "pnpm rebuild".to_owned()
                    ],
                    true
                ),
            ),
            "{}\nThe stub log:\n{}",
            result.output,
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn installs_nothing_where_the_rust_tests_run_in_a_tree_with_no_node_lockfile() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        let package_only = [NODE_PROJECT[0]];
        fx.mutated_branch(
            &["tests::b_is_two"],
            &[mutant_of_b(ZERO)],
            &[&killing],
            &package_only,
        )?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                before_the_first_run(&steps_where_the_rust_tests_ran(&fx.stub_log())),
            ),
            (Some(0), (vec![], true)),
            "{}\nThe stub log:\n{}",
            result.output,
            fx.stub_log()
        );
        Ok(())
    })
}

/// A case whose Rust tests' install fails under `stub`, and whose output says `why`.
fn refuses_and_leaves_nothing_when_the_install_fails(stub: &str, why: &[&str]) -> Result<()> {
    with_fixture(|fx| {
        fx.mutated_branch(
            &["tests::b_is_two"],
            &[mutant_of_b(ZERO)],
            &[],
            &NODE_PROJECT,
        )?;
        let result = fx.against_base(&[(stub, "1")])?;
        let said: Vec<&str> = why
            .iter()
            .copied()
            .filter(|w| !result.output.contains(w))
            .collect();
        assert_eq!(
            (result.status, said, fx.runs(), fx.leftovers()?),
            (Some(1), vec![], 0, vec![]),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_with_the_end_of_what_pnpm_said_when_it_cant_install_where_the_rust_tests_run()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    refuses_and_leaves_nothing_when_the_install_fails(
        "STUB_FAIL_INSTALL",
        &[
            "falsify: couldn't install the Node dependencies where the Rust tests run",
            "`pnpm install --offline` said:\n  pnpm --offline line 6\n",
            "  pnpm --offline line 25\n`pnpm install --prefer-offline` said:\n  pnpm --prefer-offline line 6\n",
            "  pnpm --prefer-offline line 25",
        ],
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_naming_allow_builds_when_it_cant_build_the_dependencies_where_the_rust_tests_run()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    refuses_and_leaves_nothing_when_the_install_fails(
        "STUB_FAIL_REBUILD",
        &[
            "falsify: `pnpm rebuild` couldn't run the dependencies' builds where the Rust tests run",
            "allowBuilds",
            "  ERR_PNPM_IGNORED_BUILDS Ignored build scripts: stub-dep@1.0.0",
        ],
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reports_a_mutant_whose_patch_leaves_the_file_unchanged_and_never_runs_it() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        let mutants = [
            mutant_of_b_as("stale context", "    3", "    0 /* MUTATED */"),
            mutant_of_b_as("no-op", "    2", "    2"),
            mutant_of_b(ZERO),
        ];
        fx.mutated_branch(&["tests::b_is_two"], &mutants, &[&killing], &[])?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                result.output.contains(&format!(
                    "INVALID  mutant {LIB}:5:5: stale context (its patch left"
                )),
                result
                    .output
                    .contains(&format!("INVALID  mutant {LIB}:5:5: no-op (its patch left")),
                result.output.contains(&format!("(by {LIB}:5:5: {ZERO})")),
                fx.runs(),
                result
                    .output
                    .contains("1 of the change's 3 Rust mutants run"),
            ),
            (Some(0), true, true, true, 4, true),
            "{}\nThe stub log:\n{}",
            result.output,
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_as_it_goes_how_long_each_mutant_it_ran_took_against_how_many_tests_and_killing_how_many()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let kills = [
            kill("MUTATED", "tests::b_is_two", ASSERTION),
            kill("MUTATED ONE", "tests::b_is_not_one", ASSERTION),
            kill("fn b", "tests::b_is_broken", ASSERTION),
        ];
        let kills: Vec<&str> = kills.iter().map(String::as_str).collect();
        let mutants = [
            mutant_of_b_as("stale context", "    3", "    0 /* MUTATED */"),
            mutant_of_b(ZERO),
            mutant_of_b_as("replace b -> u8 with 1", "    2", "    1 /* MUTATED ONE */"),
        ];
        let tests = [
            "tests::b_is_two",
            "tests::b_is_not_one",
            "tests::b_is_broken",
        ];
        fx.mutated_branch(&tests, &mutants, &kills, &[])?;
        let result = fx.against_base(&[])?;
        let unmutated = has_progress(
            &result.output,
            "falsify: 3 new Rust tests run unmutated in ",
            " s, 2 passing",
        );
        // Each mutant's line, less its time.
        let mutants: Vec<String> = result
            .output
            .lines()
            .filter(|l| l.starts_with("falsify: mutant "))
            .map(|l| match l.split_once(" in ") {
                Some((head, rest)) => {
                    format!(
                        "{head}{}",
                        rest.split_once(" s").map_or("", |(_, tail)| tail)
                    )
                }
                None => l.to_owned(),
            })
            .collect();
        assert_eq!(
            (result.status, unmutated, mutants),
            (
                Some(1),
                true,
                vec![
                    format!(
                        "falsify: mutant 1 of at most 100 (3 listed), against 2 tests, killed 1: \
                         {LIB}:5:5: {ZERO}"
                    ),
                    format!(
                        "falsify: mutant 2 of at most 100 (3 listed), against 1 test, killed 1: \
                         {LIB}:5:5: replace b -> u8 with 1"
                    ),
                ]
            ),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn stops_once_every_new_test_is_killed() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        let mutants = [
            mutant_of_b(ZERO),
            mutant_of_b_as("replace b -> u8 with 1", "    2", "    1 /* MUTATED */"),
        ];
        fx.mutated_branch(&["tests::b_is_two"], &mutants, &[&killing], &[])?;
        let status = fx.against_base(&[])?.status;
        assert_eq!((status, fx.runs()), (Some(0), 4));
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_no_more_mutants_than_its_cap_and_says_so_of_a_test_none_of_them_failed() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let mutants: Vec<_> = (0..4)
            .map(|i| mutant_of_b(&format!("mutant {i}")))
            .collect();
        fx.mutated_branch(&["tests::b_is_two"], &mutants, &[], &[])?;
        let judgement = fx.judge_at_most(3)?;
        assert_eq!(
            (judgement.ran, judgement.total, notes(&judgement), fx.runs()),
            (
                3,
                4,
                vec![
                    " (Rust: no mutant failed it on an assertion within the first 3; needs a control)"
                ],
                4
            ),
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn doesnt_say_it_stopped_early_when_it_ran_every_mutant() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        // One that doesn't apply, so 4 are listed and every one that applies runs.
        let mut mutants = vec![mutant_of_b_as(
            "stale context",
            "    3",
            "    0 /* MUTATED */",
        )];
        mutants.extend((0..3).map(|i| mutant_of_b(&format!("mutant {i}"))));
        fx.mutated_branch(&["tests::b_is_two"], &mutants, &[], &[])?;
        let judgement = fx.judge_at_most(3)?;
        assert_eq!(
            (judgement.ran, judgement.unapplied.len(), notes(&judgement)),
            (
                3,
                1,
                vec![" (Rust: no mutant of the change failed it on an assertion; needs a control)"]
            ),
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn the_shards_mutants_together_credit_each_kill_as_the_run_without_shards_does() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        // Names with no place: this run's output is the case's, and a place there would be one
        // outside test code.
        let mutants: Vec<_> = (0..5)
            .map(|i| {
                let mut m = mutant_of_b_as("", "    2", &format!("    0 /* M{i}X */"));
                m["name"] = json!(format!("mutant {i} of b"));
                m
            })
            .collect();
        // t1 falls to mutants 1 and 3, t2 to 2, t3 to 4, and t4 to none.
        let kills = [
            kill("M1X", "tests::t1", ASSERTION),
            kill("M3X", "tests::t1", ASSERTION),
            kill("M2X", "tests::t2", ASSERTION),
            kill("M4X", "tests::t3", ASSERTION),
        ];
        let kills: Vec<&str> = kills.iter().map(String::as_str).collect();
        let tests = ["tests::t1", "tests::t2", "tests::t3", "tests::t4"];
        fx.mutated_branch(&tests, &mutants, &kills, &[])?;
        let whole = fx.judge_shard(None, 100)?;
        let mut verdicts: Vec<_> = whole.verdicts.iter().collect();
        verdicts.sort_by_key(|v| v.test.key());
        let alone: Vec<String> = verdicts
            .iter()
            .map(|v| {
                let word = if v.outcome == Outcome::Killed {
                    "KILLED"
                } else {
                    "INVALID"
                };
                format!("  {word:<8} {}{}", v.test.key(), v.note)
            })
            .collect();
        let named = ["1/3", "2/3", "3/3"].map(Shard::parse);
        let mut ledgers = BTreeMap::new();
        for shard in named.into_iter().flatten() {
            let judged = fx.judge_shard(Some(shard), 100)?;
            assert!(judged.verdicts.is_empty(), "{:?}", judged.verdicts);
            let ledger = Ledger {
                mutants: judged.mutants,
                ..Ledger::of(
                    shard,
                    ("c", "c"),
                    "b",
                    0,
                    &judged.assignment.unwrap_or_default(),
                )
            };
            ledgers.insert(format!("falsify-ledger-head-{}", shard.index), ledger);
        }
        let gathered = gather(Half::Head, &ledgers);
        let by_shards = gathered.said.get(2..).unwrap_or_default();
        assert_eq!(
            (gathered.code, by_shards),
            (1, &alone[..]),
            "{}",
            fx.stub_log()
        );
        assert_eq!(
            alone
                .iter()
                .map(|line| line.split_once(" (").map_or("", |(_, n)| n))
                .collect::<Vec<_>>(),
            [
                "by mutant 1 of b)",
                "by mutant 2 of b)",
                "by mutant 4 of b)",
                "Rust: no mutant of the change failed it on an assertion; needs a control)",
            ]
        );
        Ok(())
    })
}

fn notes(judgement: &Judgement) -> Vec<&str> {
    judgement.verdicts.iter().map(|v| v.note.as_str()).collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_with_the_install_command_and_leaves_nothing_behind_when_cargo_mutants_cant_list()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[], &[])?;
        let result = fx.against_base(&[("STUB_MUTANTS_FAIL", "1")])?;
        assert_eq!(
            (
                result.status,
                result
                    .output
                    .contains("cargo install --locked cargo-mutants@"),
                result.output.contains("falsify: new tests run"),
                fx.leftovers()?
            ),
            (Some(1), true, false, vec![]),
            "{}",
            result.output
        );
        Ok(())
    })
}

/// How long a run's tests take to reach the mutant that hangs, the rail's builds included.
const REACHES_THE_MUTANT: Duration = Duration::from_secs(120);

/// A case that sends falsify's process group `sig` while a mutant's run hangs, as a terminal or a
/// supervisor does, and expects it to exit `code`: falsify signals nothing itself, and the signal
/// reaches the run it waits on.
fn stops_mid_mutant_on(sig: Signal, code: i32) -> Result<()> {
    with_fixture(|fx| {
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[], &[])?;
        let mut child = fx.start(&[("STUB_HANG", "1")])?;
        let nextest = fx
            .logged_pid("HANGING", REACHES_THE_MUTANT)
            .ok_or("no run hung")?;
        signal_group(child.id(), sig)?;
        let status = child.wait()?;
        assert!(stops_within(nextest, Duration::from_secs(5)));
        let linked = fx.linked.clone();
        assert_eq!(
            (
                status,
                fx.git(&linked, &["status", "--porcelain"])?,
                fs::read_to_string(linked.join(LIB))?,
                fx.leftovers()?
            ),
            (Some(code), String::new(), lib_after(), vec![])
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn on_sigint_mid_mutant_stops_the_run_and_leaves_the_checkout_clean_and_no_worktree_behind()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    stops_mid_mutant_on(Signal::INT, 130)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn on_sigterm_mid_mutant_stops_the_run_and_leaves_the_checkout_clean_and_no_worktree_behind()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    stops_mid_mutant_on(Signal::TERM, 143)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn on_a_second_ctrl_c_while_it_stops_the_rust_run_still_stops_it_and_removes_its_worktree()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[], &[])?;
        let mut child = fx.start(&[
            ("STUB_HANG", "1"),
            ("STUB_HANG_VITEST", "1"),
            ("STUB_STUBBORN", "1"),
            // The stubborn stub's 20 s already outlast the watch below.
            ("STUB_HANG_SECS", "0"),
        ])?;
        let stub = fx
            .logged_pid("HANGING", REACHES_THE_MUTANT)
            .ok_or("no run hung")?;
        signal(child.id(), Signal::INT)?;
        let termed = (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            fx.stub_log().contains("TERMED")
        });
        // falsify signals nothing: it waits for the run it is on to end, so the second Ctrl-C
        // lands while it does, and the stub sees no SIGTERM.
        let waiting = !child.has_ended()?;
        assert_eq!((termed, waiting), (false, true));
        signal(child.id(), Signal::INT)?;
        let status = child.wait()?;
        assert!(stops_within(stub, Duration::from_secs(5)));
        assert_eq!((status, fx.leftovers()?), (Some(130), vec![]));
        Ok(())
    })
}

/// A `cargo metadata` report of the fixture's crate, `hook`, and another it doesn't need.
pub(crate) fn hook_and_another() -> String {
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
            { "id": id("other"), "deps": [{ "name": "hook", "pkg": id("hook"), "dep_kinds": [{ "kind": null, "target": null }] }] },
        ], "root": null },
    })
    .to_string()
}

/// The scope of each `nextest run` and `nextest list` the stub logged, as `--workspace` or the
/// packages it named.
fn scopes(log: &str, command: &str) -> Vec<String> {
    log.lines()
        .filter_map(|l| l.strip_prefix(&format!("NEXTEST: nextest {command} ")))
        .map(|args| {
            let words: Vec<&str> = args.split(' ').collect();
            if words.contains(&"--workspace") {
                return "--workspace".to_owned();
            }
            words
                .iter()
                .zip(words.iter().skip(1))
                .filter(|(flag, _)| **flag == "--package")
                .map(|(_, name)| *name)
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn builds_only_the_crates_the_new_tests_need_in_every_run_and_lists_the_workspace() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        let metadata = hook_and_another();
        fx.mutated_branch(
            &["tests::b_is_two"],
            &[mutant_of_b(ZERO)],
            &[&killing],
            &[("metadata.json", &metadata)],
        )?;
        let result = fx.against_base(&[])?;
        let log = fx.stub_log();
        assert_eq!(
            (
                result.status,
                result.output.contains(
                    "the Rust runs build only the crates the new tests' crates need: hook"
                ),
                result.output.contains("KILLED   hook › tests::b_is_two"),
                scopes(&log, "run"),
                scopes(&log, "list"),
            ),
            (
                Some(0),
                true,
                true,
                vec!["hook".to_owned(); 4],
                vec!["--workspace".to_owned(); 2],
            ),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_with_the_whole_workspace_once_a_new_test_fails_built_with_only_its_crates() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        let metadata = hook_and_another();
        fx.mutated_branch(
            &["tests::b_is_two"],
            &[mutant_of_b(ZERO)],
            &[&killing],
            &[("metadata.json", &metadata)],
        )?;
        let result = fx.against_base(&[("STUB_NARROW_BUILD_FAILS", "1")])?;
        let mut expected = vec!["hook".to_owned()];
        expected.extend(vec!["--workspace".to_owned(); 4]);
        assert_eq!(
            (
                result.status,
                result.output.contains(
                    "a new Rust test passed unmutated only built with the whole workspace, so the \
                     Rust runs build the whole workspace"
                ),
                result.output.contains("KILLED   hook › tests::b_is_two"),
                scopes(&fx.stub_log(), "run"),
            ),
            (Some(0), true, true, expected),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn builds_the_whole_workspace_when_cargo_metadata_can_t_say_which_crates_the_tests_need()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[&killing], &[])?;
        let result = fx.against_base(&[])?;
        assert_eq!(
            (
                result.status,
                result.output.contains(
                    "the Rust runs build the whole workspace, as the crates the new tests need \
                     can't be told: not a cargo metadata report: no workspace_members"
                ),
                result.output.contains("KILLED   hook › tests::b_is_two"),
                scopes(&fx.stub_log(), "run"),
            ),
            (Some(0), true, true, vec!["--workspace".to_owned(); 4]),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_building_only_the_crates_the_new_tests_need_when_a_test_fails_with_the_whole_workspace_too()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        let failing = kill("fn b", "tests::b_fails", ASSERTION);
        let metadata = hook_and_another();
        fx.mutated_branch(
            &["tests::b_is_two", "tests::b_fails"],
            &[mutant_of_b(ZERO)],
            &[&killing, &failing],
            &[("metadata.json", &metadata)],
        )?;
        let result = fx.against_base(&[])?;
        let mut expected = vec!["hook".to_owned(), "--workspace".to_owned()];
        expected.extend(vec!["hook".to_owned(); 3]);
        assert_eq!(
            (
                result.output.contains(
                    "the new Rust tests that didn't pass unmutated built with only the crates \
                     they need didn't pass built with the whole workspace either"
                ),
                result.output.contains("KILLED   hook › tests::b_is_two"),
                result.output.contains("INVALID  hook › tests::b_fails"),
                scopes(&fx.stub_log(), "run"),
            ),
            (true, true, true, expected),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_no_test_the_whole_workspace_fails_unmutated_while_it_keeps_the_narrower_build()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        let failing = kill("fn b", "tests::b_fails", ASSERTION);
        let metadata = hook_and_another();
        fx.mutated_branch(
            &["tests::b_is_two", "tests::b_fails"],
            &[mutant_of_b(ZERO)],
            &[&killing, &failing],
            &[("metadata.json", &metadata)],
        )?;
        let result = fx.against_base(&[("STUB_WIDE_FAILS", "tests::b_is_two")])?;
        assert_eq!(
            (
                result.output.contains(
                    "INVALID  hook › tests::b_is_two (Rust: passed unmutated built with only the \
                     crates it needs, but not built with the whole workspace;"
                ),
                result.output.contains("KILLED   hook › tests::b_is_two"),
                scopes(&fx.stub_log(), "run"),
            ),
            (
                true,
                false,
                vec!["hook".to_owned(), "--workspace".to_owned()]
            ),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn stops_on_sigterm_while_cargo_metadata_runs_rather_than_build_the_whole_workspace() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let killing = kill("MUTATED", "tests::b_is_two", ASSERTION);
        fx.mutated_branch(&["tests::b_is_two"], &[mutant_of_b(ZERO)], &[&killing], &[])?;
        let written = fx.repo.with_file_name("falsify.out");
        // Long enough that the SIGTERM lands while cargo metadata runs.
        let hang = [("STUB_HANG_METADATA", "1"), ("STUB_HANG_SECS", "10")];
        let mut child = fx.start_writing(&hang, &written)?;
        let metadata = fx
            .logged_pid("HANGING", REACHES_THE_MUTANT)
            .ok_or("cargo metadata never ran")?;
        signal(child.id(), Signal::TERM)?;
        let status = child.wait()?;
        assert!(stops_within(metadata, Duration::from_secs(5)));
        let output = fs::read_to_string(&written)?;
        assert_eq!(
            (
                status,
                output.contains("the Rust runs build the whole workspace"),
                fx.leftovers()?
            ),
            (Some(143), false, vec![]),
            "{output}"
        );
        Ok(())
    })
}

/// The TypeScript test file the `Port:` cases' main has, which their branches port.
const PORTED_TS: &str = "packages/a/src/old.test.ts";
/// The integration test file of crate x that the `Port:` cases' branches add.
const PORT_RS: &str = "crates/x/tests/port.rs";

/// Gives main `b`, crate x's manifest and `PORTED_TS`, then commits on the branch, under
/// `message`, the tests `tests` of crate x's test binary `port`, failing on the lines `kills`,
/// with `extra` files, deleting `PORTED_TS` when `delete`.
fn port(
    fx: &mut Fx,
    tests: &[&str],
    kills: &[&str],
    delete: bool,
    message: &str,
    extra: &[(&str, &str)],
) -> Result<()> {
    use crate::fixture::lines;
    fx.rust_on_main(
        &["tests::kept"],
        &[
            (LIB, "fn b() -> u8 {\n    2\n}\n"),
            ("crates/x/Cargo.toml", "[package]\nname = \"x\"\n"),
            (PORTED_TS, "it(\"old\", () => {});\n"),
        ],
    )?;
    let linked = fx.linked.clone();
    let fns: String = tests
        .iter()
        .flat_map(|t| ["#[test]\nfn ", t, "() {}\n"])
        .collect();
    write(&linked, PORT_RS, &fns)?;
    write(&linked, "port-tests.txt", &lines(tests))?;
    write(&linked, "kills.txt", &lines(kills))?;
    if delete {
        fx.git(&linked, &["rm", "--quiet", PORTED_TS])?;
    }
    let mut add = vec!["add", PORT_RS, "port-tests.txt", "kills.txt"];
    for (file, text) in extra {
        write(&linked, file, text)?;
        add.push(file);
    }
    fx.git(&linked, &add)?;
    fx.commit(&["-m", "test: port", "-m", message, "-m", CONTROL])
}

/// Judges the branch against the base through the rail.
fn by_rail(fx: &Fx) -> Result<crate::fixture::Outcome> {
    fx.falsify(&["--base", &fx.base], &[])
}

/// Whether `output` says the test `name` of crate x's binary `port` is PORTED.
fn says_ported(output: &str, name: &str) -> bool {
    output.lines().any(|l| {
        l.trim_start().starts_with("PORTED")
            && l.contains(&format!("x::port › {name} (ported: "))
            && l.ends_with(&format!(" deletes {PORTED_TS})"))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_the_rust_tests_a_port_commit_adds_that_pass_unmutated_and_judges_the_rest() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let fails = kill("fn b", "fails_here", ASSERTION);
        let port_line = format!("Port: {PORTED_TS}");
        port(
            fx,
            &["adds_a_task", "fails_here"],
            &[&fails],
            true,
            &port_line,
            &[],
        )?;
        let result = by_rail(fx)?;
        assert_eq!(
            (
                result.status,
                says_ported(&result.output, "adds_a_task"),
                result
                    .output
                    .contains("x::port › fails_here (Rust: fails or doesn't run unmutated"),
                result.output.contains("Control: adds_a_task:")
            ),
            (Some(1), true, true, false),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn passes_a_branch_whose_new_rust_tests_a_port_commit_adds_and_each_passes() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let port_line = format!("Port: {PORTED_TS}");
        port(fx, &["adds_a_task"], &[], true, &port_line, &[])?;
        let result = by_rail(fx)?;
        assert_eq!(result.status, Some(0), "{}", result.output);
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_port_line_naming_a_file_its_commit_doesnt_delete() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let port_line = format!("Port: {PORTED_TS}");
        port(fx, &["adds_a_task"], &[], false, &port_line, &[])?;
        let result = by_rail(fx)?;
        assert_eq!(
            (
                result.status,
                result.output.contains(&format!(
                    "but it doesn't delete {PORTED_TS}. A Port: line names"
                )),
                result.output.contains("PORTED")
            ),
            (Some(1), true, false),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn doesnt_take_a_ported_test_whose_file_a_later_commit_changes() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let port_line = format!("Port: {PORTED_TS}");
        port(fx, &["adds_a_task"], &[], true, &port_line, &[])?;
        let linked = fx.linked.clone();
        write(&linked, PORT_RS, "#[test]\nfn adds_a_task() {}\n// later\n")?;
        fx.git(&linked, &["add", PORT_RS])?;
        fx.commit(&["-m", "test: later", "-m", CONTROL])?;
        let result = by_rail(fx)?;
        assert_eq!(
            (
                result.status,
                says_ported(&result.output, "adds_a_task"),
                result.output.contains("Control: adds_a_task:")
            ),
            (Some(1), false, true),
            "{}",
            result.output
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_the_tests_of_a_port_commit_that_changes_product_code_as_any_new_test() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let port_line = format!("Port: {PORTED_TS}");
        let lib = (LIB, "fn b() -> u8 {\n    3\n}\n");
        port(fx, &["adds_a_task"], &[], true, &port_line, &[lib])?;
        let result = by_rail(fx)?;
        assert_eq!(
            (
                result.status,
                says_ported(&result.output, "adds_a_task"),
                result.output.contains(&format!(
                    "ports {PORTED_TS} but also changes {LIB}, so the Rust tests it adds are \
                     judged as any new test is"
                ))
            ),
            (Some(1), false, true),
            "{}",
            result.output
        );
        Ok(())
    })
}

/// Crate a's integration test target `moved`, whose module `rows` the `Moved:` cases move.
const MOVED_BEFORE: &str = "mod rows {\n    #[test]\n    fn moved_case() {\n        assert_eq!(1, 1);\n    }\n\n    #[test]\n    fn changed_case() {\n        assert_eq!(2, 2);\n    }\n}\n";
/// `rows` as crate b's target `rail` has it, in a file of its own.
const ROWS_AFTER: &str = "#[test]\nfn moved_case() {\n    assert_eq!(1, 1);\n}\n\n#[test]\nfn changed_case() {\n    assert_eq!(2, 2);\n}\n";
/// The line that moves all of `rows`.
const MOVED_ROWS: &str = "Moved: a::moved › rows -> b::rail › rows";

/// Gives main `b` and crate a's target `moved`, then commits on the branch, under `message`, the
/// move of its module `rows` to crate b's target `rail` as `rows`.
fn move_rows(fx: &mut Fx, rows: &str, message: &str) -> Result<()> {
    fx.rust_on_main(
        &["tests::kept"],
        &[
            ("crates/a/Cargo.toml", &manifest("a", "")),
            ("crates/a/tests/moved.rs", MOVED_BEFORE),
            (
                "target-tests.txt",
                "a moved rows::moved_case\na moved rows::changed_case\n",
            ),
        ],
    )?;
    let linked = fx.linked.clone();
    fx.git(&linked, &["rm", "--quiet", "crates/a/tests/moved.rs"])?;
    let files = [
        ("crates/b/Cargo.toml", manifest("b", "")),
        ("crates/b/tests/rail/main.rs", "mod rows;\n".to_owned()),
        ("crates/b/tests/rail/rows.rs", rows.to_owned()),
        (
            "target-tests.txt",
            "b rail rows::moved_case\nb rail rows::changed_case\n".to_owned(),
        ),
        (LIB, "// a test\n".to_owned()),
    ];
    let mut add = vec!["add"];
    for (file, text) in &files {
        write(&linked, file, text)?;
        add.push(file);
    }
    fx.git(&linked, &add)?;
    fx.commit(&["-m", "test: move rows", "-m", message, "-m", CONTROL])
}

/// Whether `output` says the test `rows::<name>` of crate b's target `rail` is MOVED.
fn says_moved(output: &str, name: &str) -> bool {
    output.lines().any(|l| {
        l.trim_start().starts_with("MOVED")
            && l.ends_with(&format!(
                "b::rail › rows::{name} (moved: was a::moved › rows::{name})"
            ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn passes_a_branch_whose_new_rust_tests_a_moved_line_shows_are_the_bases_unchanged() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        move_rows(fx, ROWS_AFTER, MOVED_ROWS)?;
        let result = by_rail(fx)?;
        let got = (
            result.status,
            says_moved(&result.output, "moved_case"),
            says_moved(&result.output, "changed_case"),
            result
                .output
                .contains(&format!("falsify: {MOVED_ROWS} moves 2 Rust tests")),
        );
        let want = (Some(0), true, true, true);
        assert!(
            got == want,
            "status, each MOVED, the count: {got:?}, not {want:?}"
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_as_new_a_moved_test_whose_source_changed() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let changed = ROWS_AFTER.replace("assert_eq!(2, 2);", "assert_eq!(2, 2 + 0);");
        move_rows(fx, &changed, MOVED_ROWS)?;
        let result = by_rail(fx)?;
        let got = (
            result.status,
            says_moved(&result.output, "moved_case"),
            says_moved(&result.output, "changed_case"),
            result
                .output
                .contains(&format!("falsify: {MOVED_ROWS} moves 1 Rust test\n")),
            result.output.contains(
                "doesn't apply to b::rail › rows::changed_case (its source isn't the base's \
                 a::moved › rows::changed_case byte for byte, apart from its indentation), so it \
                 is judged",
            ),
            result.output.contains("Control: rows::changed_case:"),
            result.output.contains("Control: rows::moved_case:"),
        );
        let want = (Some(1), true, false, true, true, true, false);
        assert!(
            got == want,
            "status, each MOVED, the count, the refusal, each control asked: {got:?}, not {want:?}"
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_moved_line_that_names_no_test_the_base_has() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        move_rows(fx, ROWS_AFTER, "Moved: a::moved › gone -> b::rail › rows")?;
        let result = by_rail(fx)?;
        let got = (
            result.status,
            result.output.contains(
                "falsify: `Moved: a::moved › gone -> b::rail › rows` names no test of the base's: \
                 a::moved › gone holds none of the tests it would move",
            ),
            result.output.contains("MOVED"),
        );
        let want = (Some(1), true, false);
        assert!(
            got == want,
            "status, the refusal, any MOVED: {got:?}, not {want:?}"
        );
        Ok(())
    })
}
