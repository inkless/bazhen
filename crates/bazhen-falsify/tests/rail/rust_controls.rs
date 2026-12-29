//! A new Rust test's control: a commit whose message holds a ```` ```diff ```` block breaking
//! code the test's crate compiles outside its tests, or a script at the top of `scripts/` that
//! code names, and a line naming the test by its full path. The Rust half checks each break
//! before any test runs, then runs it at HEAD: the test must fail under it twice on an assertion
//! of its own, and pass again once it is undone.

use std::collections::BTreeMap;
use std::time::Duration;

use bazhen_falsify::ledger::{self, Half, Ledger};
use bazhen_falsify::rust_half::{Judgement, Outcome, RUST_DEADLINE};
use bazhen_falsify::shard::Shard;
use serde_json::json;

use crate::fixture::{
    ASSERTION, Fx, LIB, Result, lib_after, lines, mutant_of_b, with_fixture, write,
};

const TEST: &str = "tests::t1";
/// The kill of `TEST` by a break that writes `BROKEN`, on an assertion of its own.
const FAILS_UNDER_A_BREAK: &str = "BROKEN|tests::t1|crates/x/src/lib.rs:13:9";

/// A ```` ```diff ```` block of `file`, with `hunk`'s lines.
fn block(file: &str, hunk: &[&str]) -> String {
    let mut all = vec![
        "```diff".to_owned(),
        format!("--- a/{file}"),
        format!("+++ b/{file}"),
    ];
    all.extend(hunk.iter().map(|l| (*l).to_owned()));
    all.push("```".to_owned());
    lines(&all.iter().map(String::as_str).collect::<Vec<_>>())
}

/// The break of `b`, which the branch adds: it returns 3 rather than 2.
fn breaks_b() -> String {
    block(
        LIB,
        &[
            "@@ -4,3 +4,3 @@",
            " fn b() -> u8 {",
            "-    2",
            "+    3 /* BROKEN */",
            " }",
        ],
    )
}

/// The library as `lib_after` writes it, then `tail`, from line 16.
fn lib_then(tail: &str) -> String {
    format!("{}{tail}", lib_after())
}

/// A commit holding `blocks`, and a control of each of `tests`; its short name.
fn control(fx: &Fx, blocks: &[String], tests: &[&str]) -> Result<String> {
    let controls: Vec<String> = tests
        .iter()
        .map(|t| format!("Control: {t}: b gives 3 -> it fails"))
        .collect();
    let controls = controls.join("\n");
    let mut args = vec!["--allow-empty", "--cleanup=verbatim", "-m", "test: control"];
    for block in blocks {
        args.extend(["-m", block.as_str()]);
    }
    args.extend(["-m", &controls]);
    fx.commit(&args)?;
    Ok(fx
        .git(&fx.linked, &["rev-parse", "--short=12", "HEAD"])?
        .trim()
        .to_owned())
}

/// What the half came to for each new test.
fn verdicts(judgement: &Judgement) -> Vec<(Outcome, String, bool)> {
    judgement
        .verdicts
        .iter()
        .map(|v| (v.outcome, v.note.clone(), v.rename))
        .collect()
}

fn controlled(note: &str) -> Vec<(Outcome, String, bool)> {
    vec![(Outcome::Controlled, note.to_owned(), false)]
}

fn unheld(why: &str) -> Vec<(Outcome, String, bool)> {
    vec![(
        Outcome::Invalid,
        format!(" (its control doesn't hold: {why})"),
        false,
    )]
}

/// The branch adds `b` and `TEST`, with no mutant listed and `extra` files beside, and a control
/// of `TEST` breaking `blocks`; the control's short name.
fn controlled_branch(
    fx: &mut Fx,
    blocks: &[String],
    kills: &[&str],
    extra: &[(&str, &str)],
) -> Result<String> {
    fx.mutated_branch(&[TEST], &[], kills, extra)?;
    control(fx, blocks, &[TEST])
}

/// The half on the branch, with `extra` in the stubs' environment.
fn judged(fx: &Fx, extra: &[(&str, &str)]) -> Result<Judgement> {
    let start = std::time::Instant::now();
    fx.judge_with(extra, 3, RUST_DEADLINE, &|| start.elapsed())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn controls_a_new_rust_test_by_a_break_it_fails_under_twice_and_passes_once_undone() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.mutated_branch(&[TEST], &[mutant_of_b("ZERO")], &[FAILS_UNDER_A_BREAK], &[])?;
        let short = control(fx, &[breaks_b()], &[TEST])?;
        let judgement = judged(fx, &[])?;
        // Unmutated, twice under the break, once with it undone; no mutant, as the control judges.
        assert_eq!(
            (verdicts(&judgement), judgement.ran, fx.runs()),
            (controlled(&format!(" (by the break in {short})")), 0, 4),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn controls_a_new_rust_test_by_a_break_of_code_compiled_only_outside_tests() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let lib = lib_then("#[cfg(not(test))]\nfn c() -> u8 {\n    3\n}\n");
        let breaks_c = block(
            LIB,
            &[
                "@@ -17,3 +17,3 @@",
                " fn c() -> u8 {",
                "-    3",
                "+    4 /* BROKEN */",
                " }",
            ],
        );
        let short = controlled_branch(fx, &[breaks_c], &[FAILS_UNDER_A_BREAK], &[(LIB, &lib)])?;
        let judgement = judged(fx, &[])?;
        assert_eq!(
            (verdicts(&judgement), fx.runs()),
            (controlled(&format!(" (by the break in {short})")), 4),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn controls_a_new_rust_test_on_a_branch_with_no_mutant_of_its_change() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let short = controlled_branch(fx, &[breaks_b()], &[FAILS_UNDER_A_BREAK], &[])?;
        let judgement = judged(fx, &[])?;
        assert_eq!(
            (verdicts(&judgement), judgement.total, fx.runs()),
            (controlled(&format!(" (by the break in {short})")), 0, 4),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn controls_a_new_rust_test_on_a_branch_that_changes_no_rust_source() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.rust_on_main(&["tests::kept"], &[(LIB, &lib_after())])?;
        let linked = fx.linked.clone();
        write(&linked, "rust-tests.txt", &lines(&["tests::kept", TEST]))?;
        write(&linked, "kills.txt", &lines(&[FAILS_UNDER_A_BREAK]))?;
        fx.git(&linked, &["add", "rust-tests.txt", "kills.txt"])?;
        fx.commit(&["-m", "test: t1"])?;
        let short = control(fx, &[breaks_b()], &[TEST])?;
        let judgement = judged(fx, &[])?;
        assert_eq!(
            (verdicts(&judgement), fx.runs()),
            (controlled(&format!(" (by the break in {short})")), 4),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_new_rust_test_that_passes_under_its_break_unheld() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let short = controlled_branch(fx, &[breaks_b()], &[], &[])?;
        let judgement = judged(fx, &[])?;
        assert_eq!(
            (verdicts(&judgement), fx.runs()),
            (unheld(&format!("it passes under the break in {short}")), 2),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_new_rust_test_that_fails_only_once_under_its_break_unheld() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let short = controlled_branch(fx, &[breaks_b()], &[FAILS_UNDER_A_BREAK], &[])?;
        let judgement = judged(fx, &[("STUB_FLAKY", "1")])?;
        assert_eq!(
            (verdicts(&judgement), fx.runs()),
            (
                unheld(&format!(
                    "it failed only once of two runs under the break in {short}"
                )),
                3
            ),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_new_rust_test_that_still_fails_once_its_break_is_undone_unheld() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let short = controlled_branch(fx, &[breaks_b()], &[FAILS_UNDER_A_BREAK], &[])?;
        let judgement = judged(fx, &[("STUB_LEFTOVER", "1")])?;
        assert_eq!(
            (verdicts(&judgement), fx.runs()),
            (
                unheld(&format!("it still fails with the break in {short} undone")),
                4
            ),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_no_break_once_the_rust_half_s_deadline_passed() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let short = controlled_branch(fx, &[breaks_b()], &[FAILS_UNDER_A_BREAK], &[])?;
        let judgement = fx.judge_within(3, Duration::ZERO, &|| Duration::ZERO)?;
        assert_eq!(
            (verdicts(&judgement), fx.runs()),
            (
                unheld(&format!(
                    "the Rust half's 0 s deadline passed before the break in {short} ran"
                )),
                1
            ),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

/// The verdict of `TEST` under a control whose commit holds `blocks`, refused before any test
/// runs, as `why` says of its short name; the branch adds `extra` files too.
fn refused(blocks: &[String], extra: &[(&str, &str)], why: impl Fn(&str) -> String) -> Result<()> {
    with_fixture(|fx| {
        let short = controlled_branch(fx, blocks, &[FAILS_UNDER_A_BREAK], extra)?;
        let judgement = judged(fx, &[])?;
        assert_eq!(
            (verdicts(&judgement), fx.runs()),
            (unheld(&why(&short)), 0),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_control_with_no_break() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    refused(&[], &[], |short| {
        format!("commit {short} holds no ```diff block")
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_that_doesn_t_apply_to_head_saying_what_git_said_in_the_repo_s_paths()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let misses_b = block(
        LIB,
        &[
            "@@ -4,3 +4,3 @@",
            " fn b() -> u8 {",
            "-    9",
            "+    3 /* BROKEN */",
            " }",
        ],
    );
    refused(&[misses_b], &[], |short| {
        format!(
            "the break in {short} doesn't apply to HEAD: patch failed: {LIB}:4; {LIB}: patch \
             does not apply. All of a commit's ```diff blocks apply as one patch, so a block \
             that fails refuses them all, and hunks of two blocks that overlap conflict. If \
             git's message cleanup collapsed its blank lines, commit it with --cleanup=verbatim"
        )
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_of_an_item_compiled_only_for_tests_inside_product_code() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let lib = lib_then(
        "mod inner {\n    #[cfg(test)]\n    pub fn probe() -> u8 {\n        7\n    }\n}\n",
    );
    let breaks_probe = block(
        LIB,
        &[
            "@@ -18,3 +18,3 @@",
            "     pub fn probe() -> u8 {",
            "-        7",
            "+        8 /* BROKEN */",
            "     }",
        ],
    );
    refused(&[breaks_probe], &[(LIB, &lib)], |short| {
        format!("the break in {short} changes line 19 of {LIB}, which compiles only for tests")
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_that_gates_product_code_to_tests() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let gates_a = block(
        LIB,
        &[
            "@@ -1,2 +1,3 @@",
            "+#[cfg(test)] // BROKEN",
            " fn a() -> u8 {",
            "     1",
        ],
    );
    refused(&[gates_a], &[], |short| {
        format!(
            "the break in {short} writes line 1 of {LIB} as it breaks it, which compiles only for \
             tests"
        )
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_that_inserts_a_line_in_a_test_fn() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let returns_early = block(
        LIB,
        &[
            "@@ -12,2 +12,3 @@",
            "     fn twice() {",
            "+        return; // BROKEN",
            "         assert_eq!(b(), 2);",
        ],
    );
    refused(&[returns_early], &[], |short| {
        format!(
            "the break in {short} writes line 13 of {LIB} as it breaks it, which compiles only \
             for tests"
        )
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_of_code_a_feature_only_a_dev_dependency_turns_on_compiles() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let lib = lib_then("#[cfg(feature = \"tripwire\")]\nfn tripped() -> u8 {\n    5\n}\n");
    let breaks_tripped = block(
        LIB,
        &[
            "@@ -17,3 +17,3 @@",
            " fn tripped() -> u8 {",
            "-    5",
            "+    6 /* BROKEN */",
            " }",
        ],
    );
    refused(
        &[breaks_tripped],
        &[(LIB, &lib), ("metadata.json", &tripwire_metadata())],
        |short| {
            format!("the break in {short} changes line 18 of {LIB}, which compiles only for tests")
        },
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_of_a_module_file_compiled_only_under_a_dev_only_feature() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    // The gated module is moved by `#[path]`, and the break is in a module declared inside it.
    let lib = lib_then("#[cfg(feature = \"tripwire\")]\n#[path = \"trip/wire.rs\"]\nmod wire;\n");
    let child = "crates/x/src/trip/child.rs";
    let breaks_child = block(
        child,
        &[
            "@@ -1,3 +1,3 @@",
            " fn helper() -> u8 {",
            "-    1",
            "+    0",
            " }",
        ],
    );
    refused(
        &[breaks_child],
        &[
            (LIB, &lib),
            ("crates/x/src/trip/wire.rs", "mod child;\n"),
            (child, "fn helper() -> u8 {\n    1\n}\n"),
            ("metadata.json", &tripwire_metadata()),
        ],
        |short| {
            format!(
                "the break in {short}: {child} is a module compiled only under the dev-only \
                 feature `tripwire`"
            )
        },
    )
}

/// The verdict of `TEST`, as `expected` gives it for its control's short name, under a break of its
/// crate, whose own tests turn its feature `tripwire` on, with a build of that crate that fails as
/// `STUB_BUILD_NEEDS_TESTS` says.
fn with_a_build_that_needs_tests(
    needs: &str,
    expected: impl Fn(&str) -> Vec<(Outcome, String, bool)>,
) -> Result<()> {
    with_fixture(|fx| {
        let metadata = tripwire_metadata();
        let extra = [("metadata.json", metadata.as_str())];
        let short = controlled_branch(fx, &[breaks_b()], &[FAILS_UNDER_A_BREAK], &extra)?;
        let judgement = judged(fx, &[("STUB_BUILD_NEEDS_TESTS", needs)])?;
        assert_eq!(verdicts(&judgement), expected(&short), "{}", fx.stub_log());
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn controls_a_test_of_a_crate_that_builds_only_without_the_feature_its_tests_turn_on() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    with_a_build_that_needs_tests("1", |short| {
        controlled(&format!(" (by the break in {short})"))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_that_the_crate_s_build_fails_without_the_break_and_the_compiler_s_errors() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_a_build_that_needs_tests("2", |short| {
        unheld(&format!(
            "the break in {short}: `cargo build -p hook` fails at HEAD, without the break, so what \
             it compiles is unknown: error[E0432]: unresolved import `y::testing` \
             (crates/x/src/lib.rs:21)"
        ))
    })
}

/// Cargo's metadata for a crate that turns its feature `tripwire` on in its own tests, by a
/// dev-dependency on itself.
fn tripwire_metadata() -> String {
    json!({
        "packages": [{
            "id": "hook 0.1.0",
            "name": "hook",
            "targets": [],
            "manifest_path": "@PWD@/crates/x/Cargo.toml",
            "features": { "tripwire": [] },
            "dependencies": [{ "name": "hook", "kind": "dev", "features": ["tripwire"] }],
        }],
        "workspace_members": ["hook 0.1.0"],
        "resolve": { "nodes": [{ "id": "hook 0.1.0", "deps": [] }], "root": null },
    })
    .to_string()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_of_a_module_file_compiled_only_for_tests() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let lib = lib_then("#[cfg(test)]\nmod more;\n");
    let more = "crates/x/src/more.rs";
    let breaks_more = block(
        more,
        &[
            "@@ -1,3 +1,3 @@",
            " fn helper() -> u8 {",
            "-    1",
            "+    0",
            " }",
        ],
    );
    refused(
        &[breaks_more],
        &[(LIB, &lib), (more, "fn helper() -> u8 {\n    1\n}\n")],
        |short| format!("the break in {short}: {more} is a test module, compiled only for tests"),
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_of_a_crate_only_tests_build() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let other = "crates/y/src/lib.rs";
    let breaks_other = block(
        other,
        &[
            "@@ -1,3 +1,3 @@",
            " pub fn d() -> u8 {",
            "-    1",
            "+    0",
            " }",
        ],
    );
    refused(
        &[breaks_other],
        &[(other, "pub fn d() -> u8 {\n    1\n}\n")],
        |short| {
            format!(
                "the break in {short}: {other} isn't code `cargo build -p hook` compiles, which \
                 leaves out tests and what only they use"
            )
        },
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_that_adds_a_track_caller() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    // A panic in `b` would then name the test's line, as though the test asserted it.
    let marks_b = block(
        LIB,
        &[
            "@@ -4,3 +4,4 @@",
            "+#[track_caller]",
            " fn b() -> u8 {",
            "-    2",
            "+    3 /* BROKEN */",
            " }",
        ],
    );
    refused(&[marks_b], &[], |short| {
        format!(
            "the break in {short} adds a #[track_caller] at line 4 of {LIB}, which would have a \
             panic in that function name its caller's line, the test's own among them"
        )
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_of_a_block_a_cfg_macro_runs_only_under_test() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let lib = lib_then(
        "fn tripped() -> u8 {\n    if cfg!(test) {\n        5\n    } else {\n        0\n    }\n}\n",
    );
    let breaks_tripped = block(
        LIB,
        &[
            "@@ -17,3 +17,3 @@",
            "     if cfg!(test) {",
            "-        5",
            "+        6 /* BROKEN */",
            "     } else {",
        ],
    );
    refused(&[breaks_tripped], &[(LIB, &lib)], |short| {
        format!("the break in {short} changes line 18 of {LIB}, which compiles only for tests")
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn controls_a_new_rust_test_by_a_break_of_a_literal_alone() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let lib = lib_then("fn socket() -> &'static str {\n    \"bazhen.sock\"\n}\n");
        let breaks_socket = block(
            LIB,
            &[
                "@@ -16,3 +16,3 @@",
                " fn socket() -> &'static str {",
                "-    \"bazhen.sock\"",
                "+    \"BROKEN.sock\"",
                " }",
            ],
        );
        let short =
            controlled_branch(fx, &[breaks_socket], &[FAILS_UNDER_A_BREAK], &[(LIB, &lib)])?;
        let judgement = judged(fx, &[])?;
        assert_eq!(
            (verdicts(&judgement), fx.runs()),
            (controlled(&format!(" (by the break in {short})")), 4),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_of_a_build_script() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let script = "crates/x/build.rs";
    let breaks_script = block(
        script,
        &["@@ -1,2 +1,2 @@", " fn main() {", "-}", "+    panic!();}"],
    );
    refused(&[breaks_script], &[(script, "fn main() {\n}\n")], |short| {
        format!("the break in {short}: {script} is a build script")
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_no_control_of_a_test_whose_name_cant_be_selected_alone() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let name = "tests::case(1)";
        fx.mutated_branch(&[name], &[], &[], &[])?;
        control(fx, &[breaks_b()], &[name])?;
        let judgement = judged(fx, &[])?;
        assert_eq!(
            (verdicts(&judgement), fx.runs()),
            (
                vec![(
                    Outcome::Invalid,
                    " (Rust: its name can't be selected to run alone; rename it)".to_owned(),
                    true
                )],
                0
            ),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_no_control_of_two_new_tests_that_share_a_name_in_their_crate() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        let bin = [("bin-tests.txt", "tests::t1\n")];
        controlled_branch(fx, &[breaks_b()], &[FAILS_UNDER_A_BREAK], &bin)?;
        let judgement = judged(fx, &[])?;
        let shared = (
            Outcome::Invalid,
            " (Rust: another new test in its crate has that name; rename it)".to_owned(),
            true,
        );
        assert_eq!(
            (verdicts(&judgement), fx.runs()),
            (vec![shared.clone(), shared], 0),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_more_than_20_commits_with_a_rust_control_s_break_before_any_run() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        fx.mutated_branch(&[TEST], &[], &[FAILS_UNDER_A_BREAK], &[])?;
        for _ in 0..21 {
            control(fx, &[breaks_b()], &[TEST])?;
        }
        // The deadline has passed from the start, which the refusal, before anything is checked
        // or run, never reads; without it, no break would run either, so the case ends fast.
        let refusal = fx
            .judge_within(3, Duration::ZERO, &|| Duration::ZERO)
            .err()
            .map(|e| e.to_string());
        assert_eq!(
            (refusal.as_deref(), fx.runs()),
            (
                Some(
                    "falsify: 21 commits carry a Rust control's break, and falsify runs at most \
                     20. Give the controls of Rust tests that break the same code one commit."
                ),
                0
            ),
            "{}",
            fx.stub_log()
        );
        Ok(())
    })
}

/// Each new test with what the half came to for it, by test.
fn by_test(judgement: &Judgement) -> Vec<(String, Outcome, String)> {
    let mut all: Vec<_> = judgement
        .verdicts
        .iter()
        .map(|v| (v.test.path.clone(), v.outcome, v.note.clone()))
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

/// The new tests another shard judges, of `tests`.
fn elsewhere_of(judgement: &Judgement, tests: &[&str]) -> Vec<String> {
    let mut all: Vec<String> = (judgement.elsewhere.iter())
        .map(|t| t.path.clone())
        .filter(|path| tests.contains(&path.as_str()))
        .collect();
    all.sort();
    all
}

/// What the run came to for each new test, by path, without the notes.
fn outcomes(judgement: &Judgement) -> Vec<(String, Outcome)> {
    by_test(judgement)
        .into_iter()
        .map(|(path, outcome, _)| (path, outcome))
        .collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn the_shards_of_a_run_with_controls_and_mutants_judge_each_new_rust_test_as_the_run_without_shards_does()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    with_fixture(|fx| {
        // t1 and t2 each held by a break of its own, so a shard each; t3 the mutant's to kill.
        let (t1, t2, t3) = ("tests::t1", "tests::t2", "tests::t3");
        let kills = [
            format!("BROKEN|{t1}|{ASSERTION}"),
            format!("BROKEN|{t2}|{ASSERTION}"),
            format!("MUTATED|{t3}|{ASSERTION}"),
        ];
        let kills: Vec<&str> = kills.iter().map(String::as_str).collect();
        fx.mutated_branch(&[t1, t2, t3], &[mutant_of_b("ZERO")], &kills, &[])?;
        let first = control(fx, &[breaks_b()], &[t1])?;
        let second = control(fx, &[breaks_b()], &[t2])?;
        let whole = fx.judge_shard(None, 3)?;
        let named = ["1/2", "2/2"].map(Shard::parse);
        let shards = [fx.judge_shard(named[0], 3)?, fx.judge_shard(named[1], 3)?];
        let assigned = shards.each_ref().map(|s| s.assignment.clone());
        assert_eq!(whole.assignment, None);
        assert!(assigned[0].is_some(), "{}", fx.stub_log());
        assert_eq!(assigned[0], assigned[1]);
        let ledgers: BTreeMap<_, _> = named
            .iter()
            .zip(shards.iter())
            .filter_map(|(shard, judged)| {
                let ledger = Ledger {
                    mutants: judged.mutants.clone(),
                    ..Ledger::of((*shard)?, ("c", "c"), "b", 0, judged.assignment.as_ref()?)
                };
                Some((format!("falsify-ledger-head-{}", ledger.shard), ledger))
            })
            .collect();
        let gathered = ledger::gather(Half::Head, &ledgers);
        // The controls' verdicts, each told by the one shard that judged it, as the run without
        // shards told them.
        let mut together: Vec<_> = shards.iter().flat_map(by_test).collect();
        together.sort_by(|a, b| a.0.cmp(&b.0));
        let controlled: Vec<_> = (by_test(&whole).into_iter())
            .filter(|(_, outcome, _)| *outcome == Outcome::Controlled)
            .collect();
        let told = vec![
            (
                t1.to_owned(),
                Outcome::Controlled,
                format!(" (by the break in {first})"),
            ),
            (
                t2.to_owned(),
                Outcome::Controlled,
                format!(" (by the break in {second})"),
            ),
        ];
        assert_eq!(
            (together, controlled, outcomes(&whole)),
            (
                told.clone(),
                told,
                vec![
                    (t1.to_owned(), Outcome::Controlled),
                    (t2.to_owned(), Outcome::Controlled),
                    (t3.to_owned(), Outcome::Killed),
                ]
            )
        );
        // One control a shard, each the other shard's elsewhere.
        let judged = shards.each_ref().map(|s| {
            by_test(s)
                .into_iter()
                .map(|(path, _, _)| path)
                .collect::<Vec<_>>()
        });
        assert_eq!(
            shards.each_ref().map(|s| elsewhere_of(s, &[t1, t2])),
            [judged[1].clone(), judged[0].clone()]
        );
        assert_eq!(judged.each_ref().map(Vec::len), [1, 1]);
        // The mutant's, which gather merges from every shard. Its line names the mutant's place,
        // so the comparison says only whether it held: a place in this case's failure would be
        // one outside test code.
        let alone: Vec<String> = whole
            .verdicts
            .iter()
            .filter(|v| v.outcome == Outcome::Killed)
            .map(|v| format!("  {:<8} {}{}", "KILLED", v.test.key(), v.note))
            .collect();
        let by_shards = gathered.said.get(2..).unwrap_or_default();
        assert!(
            gathered.code == 0 && by_shards == alone,
            "gather exited {} and said {} lines of the mutant's verdicts, for the run without \
             shards' {}",
            gathered.code,
            by_shards.len(),
            alone.len()
        );
        Ok(())
    })
}
