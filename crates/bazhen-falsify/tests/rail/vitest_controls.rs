//! The vitest half's cases of a `Control:` whose break falsify runs, for a branch that controls a
//! test reverting can't judge. A control's commit is named by its place
//! among the case's commits, `<0>` and on, as a guard's is. The case of a break that leaves a file
//! signalling isn't here: the rail runs only in the sandbox, where that check always passes.

use crate::fixture::{CONTROL, Result, SOURCE, TEST};
use crate::vitest_binaries::{CLI_MAIN, CLI_TEST, OTHER_CRATE};
use crate::vitest_guards::{
    CONTROLLABLE, IMPORTS, MARK, Refusal, V2, Verdict, break_of, breaks_v, breaks_v_to, guard_line,
    marked, no_verdict, not_its_own, test_file, test_in, test_support,
};
use crate::vitest_half::{Leg, STRAYS, asks_control, judged, leftovers_of};

/// The most commits with a control's break falsify runs.
const MAX_CONTROLS: usize = 30;
const V1: &str = "export const v = 1;";
/// The stub's setting, beside `SURVIVES`, that makes the test `CONTROLLABLE`.
const LOADS_ONLY_AT_HEAD: (&str, &str) = ("STUB_LOAD_IF", "v = 1");

/// The verdict on `caps` when its control doesn't hold, for the reason `why`.
fn uncontrolled(why: &str) -> Verdict {
    Verdict {
        status: Some(1),
        line: format!("INVALID  {TEST} › caps (its control doesn't hold: {why})"),
        leftovers: Vec::new(),
    }
}

fn controlled_verdict() -> Verdict {
    Verdict {
        status: Some(0),
        line: format!("CONTROLLED {TEST} › caps"),
        leftovers: Vec::new(),
    }
}

/// A refusal of a control's break of `file`, for not being source the test imports.
fn not_imported(file: &str) -> impl Fn(&str) -> String {
    move |commit| format!("the break in {commit}: {file} isn't source the test imports")
}

impl Leg {
    /// A commit of `blocks` and the control of `caps`; its short name.
    fn controlled(&self, blocks: &[String]) -> Result<String> {
        self.guard_commit(blocks, &[CONTROL], "verbatim")
    }

    /// What falsify printed beside `caps`, `CONTROLLABLE` but for `extra`, each of `commits` by
    /// its place.
    fn control_verdict(&mut self, extra: &[(&str, &str)], commits: &[String]) -> Result<Verdict> {
        self.guard_verdict(&[&[LOADS_ONLY_AT_HEAD][..], extra].concat(), commits)
    }

    /// Falsify's verdict on `caps`, INVALID by reverting, under one control's marker break.
    fn under_one_control(&mut self, extra: &[(&str, &str)]) -> Result<Verdict> {
        let commit = self.controlled(&[breaks_v()])?;
        self.control_verdict(extra, &[commit])
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_on_an_invalid_test_until_a_commit_on_the_branch_holds_a_control_whose_break_fails_it()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = (
        (Some(1), true),
        (Some(1), true),
        (Some(0), true, true),
        Vec::<String>::new(),
    );
    judged(&expected, |leg| {
        let before = leg.against_base(&CONTROLLABLE)?;
        let bare = leg.controlled(&[])?;
        let unbroken = leg.against_base(&CONTROLLABLE)?;
        leg.git(&["reset", "--quiet", "--hard", "HEAD~1"])?;
        let commit = leg.controlled(&[breaks_v()])?;
        leg.fx.commit(&["--allow-empty", "-m", "chore: later"])?;
        let after = leg.against_base(&CONTROLLABLE)?;
        Ok((
            (
                before.status,
                before.output.contains(&format!("\n{}\n", asks_control())),
            ),
            (
                unbroken.status,
                unbroken.output.contains(&format!(
                    "(its control doesn't hold: commit {bare} holds no ```diff block)"
                )),
            ),
            (
                after.status,
                after
                    .output
                    .contains(&format!("  CONTROLLED {TEST} › caps\n")),
                after.output.contains(&format!(
                    "under the break in {commit}: AssertionError: expected 2 to be 3"
                )),
            ),
            leftovers_of(leg)?,
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_controlled_test_invalid_when_it_passes_under_the_break() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&uncontrolled("it passes under the break in <0>"), |leg| {
        leg.under_one_control(&[("STUB_FAIL_IF", "NOT THERE")])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_controlled_test_invalid_when_it_times_out_under_the_break() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fail = format!("Error: Test timed out in 30000ms.\\n    at {TEST}:3:5");
    judged(&uncontrolled(&no_verdict()), |leg| {
        leg.under_one_control(&[("STUB_FAIL_AS", &fail)])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_controlled_test_invalid_when_it_fails_on_a_type_error_at_its_own_frame() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fail = format!("TypeError: v is undefined\\n    at {TEST}:3:5");
    judged(&uncontrolled(&not_its_own()), |leg| {
        leg.under_one_control(&[("STUB_FAIL_AS", &fail)])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_controlled_test_invalid_when_it_fails_on_an_assertion_in_a_helper() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fail = format!(
        "AssertionError: expected 2 to be 3\\n    at packages/a/src/helper.ts:1:1\\n    at \
         {TEST}:3:5"
    );
    judged(&uncontrolled(&not_its_own()), |leg| {
        leg.under_one_control(&[("STUB_FAIL_AS", &fail)])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_controlled_test_invalid_when_it_fails_at_head_without_the_break() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(
        &uncontrolled(
            "it doesn't pass at HEAD without a break, so a break failing it shows nothing",
        ),
        |leg| leg.under_one_control(&[("STUB_FAIL_IF", V2)]),
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_before_it_applies_anything_a_break_of_a_test_file_test_support_a_manifest_or_a_file_the_test_doesn_t_import()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fixture = "packages/a/src/store/fixture.ts";
    let manifest = "packages/a/package.json";
    let unloaded = "packages/a/src/other.ts";
    let (as_test, as_fixture) = (test_file(TEST), test_support(fixture));
    let (as_manifest, as_unloaded) = (not_imported(manifest), not_imported(unloaded));
    let imports = IMPORTS.trim_end();
    let name = "{ \"name\": \"a\" }";
    let breaks: [Refusal<'_>; 4] = [
        (
            TEST.to_owned(),
            break_of(TEST, imports, &marked(imports)),
            &as_test,
        ),
        (
            test_in("store"),
            break_of(
                fixture,
                "export const f = 2;",
                &marked("export const f = 2;"),
            ),
            &as_fixture,
        ),
        (
            test_in("manifest"),
            break_of(manifest, name, &marked(name)),
            &as_manifest,
        ),
        (
            test_in("other"),
            break_of(
                unloaded,
                "export const h = 2;",
                &marked("export const h = 2;"),
            ),
            &as_unloaded,
        ),
    ];
    let lines: Vec<String> = breaks
        .iter()
        .enumerate()
        .map(|(i, (file, _, why))| {
            format!(
                "INVALID  {file} › caps (its control doesn't hold: {})",
                why(&format!("<{i}>"))
            )
        })
        .collect();
    let head = format!("{IMPORTS}import {{ f }} from \"./store/fixture.ts\";\n");
    judged(&(Some(1), lines, Vec::new()), |leg| {
        leg.amend_branch(&[
            (fixture, "export const f = 2;\n"),
            (manifest, &format!("{name}\n")),
            (unloaded, "export const h = 2;\n"),
        ])?;
        let control = |file: &str| format!("Control: {file} › caps: marks it broken -> it fails");
        let (status, printed) =
            leg.refused_each_by(&head, &breaks, &control, &[LOADS_ONLY_AT_HEAD])?;
        Ok((status, printed, leg.sources_under_breaks()))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn controls_a_test_on_a_branch_with_no_source_change_by_a_break_of_code_the_test_pins() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = (
        true,
        Some(0),
        true,
        true,
        vec![Some(marked(V1))],
        Vec::<String>::new(),
    );
    judged(&expected, |leg| {
        leg.amend_branch(&[(SOURCE, &format!("{V1}\n"))])?;
        let before = leg.surviving(&[])?;
        let commit = leg.controlled(&[break_of(SOURCE, V1, &marked(V1))])?;
        let after = leg.surviving(&[])?;
        Ok((
            before
                .output
                .contains("This branch adds tests but no source change to revert."),
            after.status,
            after
                .output
                .contains(&format!("  CONTROLLED {TEST} › caps\n")),
            after
                .output
                .contains(&format!("under the break in {commit}: AssertionError")),
            leg.sources_under_breaks(),
            leftovers_of(leg)?,
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_the_break_of_an_each_test_whose_results_keep_its_title_on_a_branch_with_no_source_change()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = ((Some(1), true), (Some(0), true, true));
    judged(&expected, |leg| {
        leg.amend_branch(&[
            (SOURCE, &format!("{V1}\n")),
            (
                TEST,
                &format!("{IMPORTS}it(\"v\", () => {{}});\nit.each([0])(\"caps\", () => {{}});\n"),
            ),
        ])?;
        let bare = leg.controlled(&[])?;
        let unbroken = leg.surviving(&[])?;
        leg.git(&["reset", "--quiet", "--hard", "HEAD~1"])?;
        let commit = leg.controlled(&[break_of(SOURCE, V1, &marked(V1))])?;
        let after = leg.surviving(&[])?;
        Ok((
            (
                unbroken.status,
                unbroken.output.contains(&format!(
                    "  INVALID  {TEST} › caps (its control doesn't hold: commit {bare} holds no \
                     ```diff block)\n"
                )),
            ),
            (
                after.status,
                after
                    .output
                    .contains(&format!("  CONTROLLED {TEST} › caps\n")),
                after
                    .output
                    .contains(&format!("under the break in {commit}: AssertionError")),
            ),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_commit_carrying_both_guard_and_control_lines_before_it_installs_anything() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true, false), |leg| {
        let commit = leg.guard_commit(&[breaks_v()], &[&guard_line(), CONTROL], "verbatim")?;
        let result = leg.against_base(&CONTROLLABLE)?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "Give each kind a commit of its own:\n  {commit}\n"
            )),
            leg.log().contains("ARGS: install"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_as_many_controls_breaks_as_falsify_allows() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(controlled_verdict(), MAX_CONTROLS), |leg| {
        for i in 0..MAX_CONTROLS {
            leg.controlled(&[breaks_v_to(&format!("\"{MARK} {i}\";"))])?;
        }
        Ok((
            leg.control_verdict(&[], &[])?,
            leg.sources_under_breaks().len(),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_more_controls_breaks_than_falsify_runs_before_it_installs_anything() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true, false), |leg| {
        for _ in 0..=MAX_CONTROLS {
            leg.controlled(&[breaks_v()])?;
        }
        let result = leg.against_base(&CONTROLLABLE)?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "{} commits carry a control's break, and falsify runs at most {MAX_CONTROLS}",
                MAX_CONTROLS + 1
            )),
            leg.log().contains("ARGS: install"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn prints_and_doesn_t_run_a_control_of_a_test_reverting_killed() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(0), true, 0_usize), |leg| {
        leg.controlled(&[breaks_v()])?;
        let result = leg.against_base(&[])?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "so their breaks didn't run:\n  {TEST} › caps (KILLED)\n"
            )),
            leg.sources_under_breaks().len(),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_on_a_control_naming_no_new_test() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        let stray = format!("Control: {TEST} › nothing: marks v broken");
        leg.guard_commit(
            &[breaks_v()],
            &[&format!("{stray} -> expected 2, got 3")],
            "verbatim",
        )?;
        let result = leg.against_base(&[])?;
        Ok((
            result.status,
            result.output.contains(&format!("{STRAYS}\n  {stray}\n")),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_on_a_control_naming_a_rust_test_the_base_already_has() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        leg.fx.rust_on_main(&["tests::kept"], &[])?;
        let stray = "Control: tests::kept: drop the check";
        leg.fx.commit(&[
            "--allow-empty",
            "-m",
            "test: control",
            "-m",
            &format!("{stray} -> it fails"),
        ])?;
        let result = leg.against_base(&[])?;
        Ok((
            result.status,
            result.output.contains(&format!("{STRAYS}\n  {stray}\n")),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_a_test_that_runs_a_rust_binary_for_a_control_line_alone_and_takes_one() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true, Some(0), true), |leg| {
        let before = leg.change_cli(OTHER_CRATE, &[("STUB_STATUS", "passed")], &[])?;
        let control = format!("Control: {CLI_TEST} › caps: x -> y");
        leg.fx
            .commit(&["--allow-empty", "-m", "test: control", "-m", &control])?;
        let base = leg.head("HEAD~2")?;
        let after = leg.falsify(
            &["--base", &base],
            &[
                ("STUB_SOURCE", CLI_MAIN),
                ("STUB_TEST", CLI_TEST),
                ("STUB_STATUS", "passed"),
            ],
        )?;
        Ok((
            before.status,
            before
                .output
                .contains("These run a Rust binary, so each needs a control of its own."),
            after.status,
            after.output.contains(&format!(
                "  INVALID  {CLI_TEST} › caps (passed; unrelated to the source change) \
                 (controlled by name: runs target/release/bazhen)\n"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_a_line_alone_for_a_test_vitest_titles_each_case_of_and_runs_no_break_of_it() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    let title = "caps %s";
    judged(&(Some(1), true, Some(0), true, 0_usize), |leg| {
        leg.amend_branch(&[(
            TEST,
            &format!("{IMPORTS}it(\"v\", () => {{}});\nit.each([1])(\"{title}\", () => {{}});\n"),
        )])?;
        let before = leg.against_base(&[])?;
        leg.guard_commit(
            &[breaks_v()],
            &[&format!(
                "Control: {TEST} › {title}: marks v broken -> it fails"
            )],
            "verbatim",
        )?;
        let after = leg.against_base(&[])?;
        Ok((
            before.status,
            before.output.contains(&format!(
                "Falsify runs the break if HEAD's run has a result under that title, and takes \
                 the line alone if it has none, so break the code by hand first and confirm the \
                 test fails on its assertion:\n  Control: {TEST} › {title}: <what you broke> -> \
                 <how it failed>\n"
            )),
            after.status,
            after.output.contains(&format!(
                "  INVALID  {TEST} › {title} (controlled by name: vitest titles each case from its \
                 title)\n"
            )),
            leg.sources_under_breaks().len(),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_the_break_of_a_test_written_with_each_whose_results_keep_its_title() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = ((Some(1), true), (Some(0), true, true));
    judged(&expected, |leg| {
        leg.amend_branch(&[(
            TEST,
            &format!("{IMPORTS}it(\"v\", () => {{}});\nit.each([0])(\"caps\", () => {{}});\n"),
        )])?;
        let bare = leg.controlled(&[])?;
        let unbroken = leg.against_base(&CONTROLLABLE)?;
        leg.git(&["reset", "--quiet", "--hard", "HEAD~1"])?;
        let commit = leg.controlled(&[breaks_v()])?;
        let after = leg.against_base(&CONTROLLABLE)?;
        Ok((
            (
                unbroken.status,
                unbroken.output.contains(&format!(
                    "  INVALID  {TEST} › caps (its control doesn't hold: commit {bare} holds no \
                     ```diff block)\n"
                )),
            ),
            (
                after.status,
                after
                    .output
                    .contains(&format!("  CONTROLLED {TEST} › caps\n")),
                after.output.contains(&format!(
                    "under the break in {commit}: AssertionError: expected 2 to be 3"
                )),
            ),
        ))
    })
}

/// Rewrites the branch so it adds the CLI's crate, and `files`, and its test file has `head` above
/// the `caps` test; commits the bare control of `caps`, and gives falsify's run against the base
/// with `caps` `CONTROLLABLE`: its status, and whether its control doesn't hold for want of a
/// break.
fn bare_control_of_a_test_beside_a_binary(
    leg: &mut Leg,
    head: &str,
    files: &[(&str, &str)],
) -> Result<(Option<i32>, bool)> {
    let test = leg.branch_test(head)?;
    let mut amended = vec![
        (CLI_MAIN, "fn main() {}\n"),
        ("crates/bazhen/Cargo.toml", "[package]\nname = \"bazhen\"\n"),
        (TEST, test.as_str()),
    ];
    amended.extend(files);
    leg.amend_branch(&amended)?;
    let bare = leg.controlled(&[])?;
    let result = leg.against_base(&CONTROLLABLE)?;
    Ok((
        result.status,
        result.output.contains(&format!(
            "(its control doesn't hold: commit {bare} holds no ```diff block)\n"
        )),
    ))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_a_break_of_a_test_whose_file_names_a_binary_only_in_a_comment() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        let head = format!("{IMPORTS}// as \"target/release/bazhen\" would\n");
        bare_control_of_a_test_beside_a_binary(leg, &head, &[])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_a_break_of_a_test_that_reaches_a_binary_only_through_an_import_s_import() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        let head = format!("{IMPORTS}import {{ cli }} from \"./via.ts\";\n");
        bare_control_of_a_test_beside_a_binary(
            leg,
            &head,
            &[
                (
                    "packages/a/src/via.ts",
                    "export { cli } from \"./cli.ts\";\n",
                ),
                (
                    "packages/a/src/cli.ts",
                    "export const cli = \"target/release/bazhen\";\n",
                ),
            ],
        )
    })
}
