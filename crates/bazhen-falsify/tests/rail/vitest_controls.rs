//! The vitest half's cases of a `Control:` whose break falsify runs, for a branch that controls a
//! test reverting can't judge. A control's commit is named by its place
//! among the case's commits, `<0>` and on, as a guard's is. The case of a break that leaves a file
//! signalling isn't here: the rail runs only in the sandbox, where that check always passes.

use crate::fixture::{CONTROL, Result, SOURCE, TEST};
use crate::vitest_binaries::{CLI_MAIN, CLI_SAID, CLI_TEST, OTHER_CRATE};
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

/// The first line of a config beside a package's `src/`, which reverting never touches.
const CONFIG_AT_HEAD: &str = "export default { base: \"/\" };";

impl Leg {
    /// Falsify's verdict on `caps`, its test also importing `config` as `import`, under one
    /// control's marker break of `config`, which the branch adds beside `files`.
    fn under_a_config_break(
        &mut self,
        config: &str,
        import: &str,
        files: &[(&str, &str)],
    ) -> Result<Verdict> {
        let test =
            format!("{IMPORTS}{import}\nit(\"v\", () => {{}});\nit(\"caps\", () => {{}});\n");
        let config_text = format!("{CONFIG_AT_HEAD}\n");
        let mut branch = vec![(config, config_text.as_str()), (TEST, test.as_str())];
        branch.extend_from_slice(files);
        self.amend_branch(&branch)?;
        let commit =
            self.controlled(&[break_of(config, CONFIG_AT_HEAD, &marked(CONFIG_AT_HEAD))])?;
        self.control_verdict(&[], &[commit])
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn controls_a_test_by_a_break_of_a_config_outside_src_it_imports_by_a_relative_path() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&controlled_verdict(), |leg| {
        leg.under_a_config_break(
            "packages/a/vite.config.ts",
            "import config from \"../vite.config.ts\";",
            &[],
        )
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_control_s_break_of_a_config_in_a_package_the_test_imports_only_by_its_name()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let config = "packages/b/vite.config.ts";
    judged(&uncontrolled(&not_imported(config)("<0>")), |leg| {
        leg.under_a_config_break(
            config,
            "import { b } from \"@bazhen/b\";",
            &[
                ("packages/b/package.json", "{ \"name\": \"@bazhen/b\" }\n"),
                ("packages/b/src/index.ts", "export const b = 2;\n"),
            ],
        )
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
fn runs_the_break_of_a_test_written_with_each_over_every_case_vitest_places_on_its_call()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let title = "caps %s";
    let expected = ((Some(0), true, true), (Some(1), true));
    judged(&expected, |leg| {
        // Its call is on line 3, where the stub places both its cases.
        leg.amend_branch(&[(
            TEST,
            &format!(
                "{IMPORTS}it(\"v\", () => {{}});\nit.each([1, 2])(\"{title}\", () => {{}});\n"
            ),
        )])?;
        let commit = leg.guard_commit(
            &[breaks_v()],
            &[&format!(
                "Control: {TEST} › {title}: marks v broken -> each case fails"
            )],
            "verbatim",
        )?;
        let cases = [("STUB_CASES", "2"), ("STUB_CASE_LINE", "3")];
        let every = leg.against_base(&[&CONTROLLABLE[..], &cases[..]].concat())?;
        let one_passes = leg.against_base(
            &[
                &CONTROLLABLE[..],
                &cases[..],
                &[("STUB_PASSING_CASE", "2")][..],
            ]
            .concat(),
        )?;
        Ok((
            (
                every.status,
                every
                    .output
                    .contains(&format!("  CONTROLLED {TEST} › {title}\n")),
                every.output.contains(&format!(
                    "under the break in {commit}: AssertionError: expected 2 to be 3"
                )),
            ),
            (
                one_passes.status,
                one_passes.output.contains(&format!(
                    "  INVALID  {TEST} › {title} (its control doesn't hold: its case \"caps 2\" \
                     passes under the break in {commit})\n"
                )),
            ),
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

/// The CLI's main at the base and at HEAD, where `cli_on_main` puts it.
const CLI_AT_HEAD: &str = "fn main() {}";
/// The stub's setting that fails a test while the CLI it runs says MARK, as `breaks_cli` makes it.
const FAILS_ON_A_BROKEN_CLI: (&str, &str) = ("STUB_FAIL_IF_RAN", MARK);
/// The most commits whose break may rebuild a binary falsify runs.
const MAX_REBUILDS: usize = 5;

/// The break of the CLI's main the stub fails a test that runs it under.
fn breaks_cli() -> String {
    break_of(CLI_MAIN, CLI_AT_HEAD, &marked(CLI_AT_HEAD))
}

impl Leg {
    /// Puts the CLI's crate and another on main, and rewrites the branch so its test file names the
    /// CLI's release binary in its own code, above `caps`, and it has `files`.
    fn cli_on_main(&mut self, files: &[(&str, &str)]) -> Result<()> {
        let main = format!("{CLI_AT_HEAD}\n");
        self.fx.rust_on_main(
            &[],
            &[
                (CLI_MAIN, &main),
                ("crates/bazhen/Cargo.toml", "[package]\nname = \"bazhen\"\n"),
                (OTHER_CRATE, "pub fn f() {}\n"),
                ("crates/holder/Cargo.toml", "[package]\nname = \"holder\"\n"),
            ],
        )?;
        let test = self.branch_test(&format!(
            "{IMPORTS}const cli = \"target/release/bazhen\";\n"
        ))?;
        let mut amended = vec![(TEST, test.as_str())];
        amended.extend(files);
        self.amend_branch(&amended)
    }

    /// The commits of the branch's change to the CLI's test that `change_cli` made, then a commit
    /// holding `blocks` and a control of the CLI's test; falsify's run against the base, its test
    /// passing but for `extra`, and the control's commit.
    fn cli_controlled(
        &mut self,
        blocks: &[String],
        extra: &[(&str, &str)],
    ) -> Result<(crate::fixture::Outcome, String)> {
        let line = format!("Control: {CLI_TEST} › caps: marks the CLI broken -> it fails");
        let commit = self.guard_commit(blocks, &[&line], "verbatim")?;
        let base = self.head("HEAD~2")?;
        let stub = [
            ("STUB_SOURCE", CLI_MAIN),
            ("STUB_TEST", CLI_TEST),
            ("STUB_STATUS", "passed"),
        ];
        let result = self.falsify(&["--base", &base], &[&stub[..], extra].concat())?;
        Ok((result, commit))
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn controls_a_test_that_runs_a_rust_binary_by_a_break_of_the_rust_it_is_built_from() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let old = "fn main() { old }";
    let expected = (Some(1), true, Some(0), true, vec![Some(marked(old))]);
    judged(&expected, |leg| {
        let before = leg.change_cli(OTHER_CRATE, &[("STUB_STATUS", "passed")], &[])?;
        let (after, _) = leg.cli_controlled(
            &[break_of(CLI_MAIN, old, &marked(old))],
            &[FAILS_ON_A_BROKEN_CLI],
        )?;
        Ok((
            before.status,
            before.output.contains(&format!(
                "These run a Rust binary. Each needs a control of its own: a commit on the branch \
                 whose message holds a ```diff block breaking the source the test imports, or the \
                 Rust a binary it names is built from, and a line naming the test by its file and \
                 title. Falsify builds HEAD's binaries, and rebuilds those the break changes; the \
                 test must pass at HEAD and fail under the break on an assertion of its own:\n  \
                 Control: {CLI_TEST} › caps: <what you broke> -> <how it failed>\n"
            )),
            after.status,
            after
                .output
                .contains(&format!("  CONTROLLED {CLI_TEST} › caps (")),
            leg.logged_under_breaks(CLI_SAID),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_bare_control_line_of_a_test_that_runs_a_rust_binary_unheld() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        leg.change_cli(OTHER_CRATE, &[("STUB_STATUS", "passed")], &[])?;
        let (after, bare) = leg.cli_controlled(&[], &[])?;
        Ok((
            after.status,
            after.output.lines().any(|l| {
                l.starts_with(&format!("  INVALID  {CLI_TEST} › caps "))
                    && l.ends_with(&format!(
                        "(its control doesn't hold: commit {bare} holds no ```diff block)"
                    ))
            }),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_test_that_runs_a_rust_binary_invalid_when_it_passes_under_a_break_of_the_rust()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&uncontrolled("it passes under the break in <0>"), |leg| {
        leg.cli_on_main(&[])?;
        let commit = leg.controlled(&[breaks_cli()])?;
        leg.control_verdict(&[], &[commit])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_each_break_after_the_first_against_head_s_binary_rebuilding_only_for_one_of_its_rust()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = (
        controlled_verdict(),
        vec![Some(marked(CLI_AT_HEAD)), Some(CLI_AT_HEAD.to_owned())],
        3_usize,
    );
    judged(&expected, |leg| {
        leg.cli_on_main(&[])?;
        // The newer commit's break runs first.
        let source = leg.controlled(&[breaks_v()])?;
        let rust = leg.controlled(&[breaks_cli()])?;
        Ok((
            leg.control_verdict(&[FAILS_ON_A_BROKEN_CLI], &[source, rust])?,
            leg.logged_under_breaks(CLI_SAID),
            // The base's, HEAD's, and one under the break of the CLI's main.
            leg.log()
                .lines()
                .filter(|l| l.starts_with("BUILD: "))
                .count(),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_test_invalid_when_its_binary_doesn_t_build_under_its_control_s_break() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let why = "target/release/bazhen doesn't build under the break in <0>: cargo said: \
               error[E0425]: cannot find value `x` in this scope";
    judged(&uncontrolled(why), |leg| {
        leg.cli_on_main(&[])?;
        let commit = leg.controlled(&[breaks_cli()])?;
        leg.control_verdict(&[("STUB_FAIL_BUILD_IF", MARK)], &[commit])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_the_break_after_one_its_binary_doesn_t_build_under_against_head_s_binary() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let why = "target/release/bazhen doesn't build under the break in <1>: cargo said: \
               error[E0425]: cannot find value `x` in this scope";
    let expected = (uncontrolled(why), vec![Some(CLI_AT_HEAD.to_owned())]);
    judged(&expected, |leg| {
        leg.cli_on_main(&[])?;
        // The newer commit's break runs first, and cargo writes its binary before it fails.
        let source = leg.controlled(&[breaks_v()])?;
        let rust = leg.controlled(&[breaks_cli()])?;
        Ok((
            leg.control_verdict(
                &[("STUB_FAIL_BUILD_IF", MARK), FAILS_ON_A_BROKEN_CLI],
                &[source, rust],
            )?,
            leg.logged_under_breaks(CLI_SAID),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_head_and_its_breaks_without_a_binary_the_base_built_that_head_s_workspace_drops()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let old_main = "crates/old/src/main.rs";
    judged(&(controlled_verdict(), 1_usize, 0_usize), |leg| {
        leg.fx.rust_on_main(
            &[],
            &[
                (old_main, "fn main() {}\n"),
                ("crates/old/Cargo.toml", "[package]\nname = \"old\"\n"),
            ],
        )?;
        leg.cli_on_main(&[])?;
        let test = leg.branch_test(&format!(
            "{IMPORTS}const cli = \"target/release/bazhen\";\nconst old = \"target/release/old\";\n"
        ))?;
        // HEAD keeps the crate, so the test reaches its binary, but not the binary: the base,
        // its Rust reverted, builds `old`, and HEAD's build has none to build.
        leg.git(&["rm", "--quiet", old_main])?;
        leg.amend_branch(&[(TEST, &test)])?;
        let commit = leg.controlled(&[breaks_v()])?;
        let verdict = leg.control_verdict(&[], &[commit])?;
        let log = leg.log();
        Ok((
            verdict,
            // The base's build, the only one that builds it.
            log.lines()
                .filter(|l| l.starts_with("BUILD: ") && l.contains(" --bin old"))
                .count(),
            // HEAD's run and the break's, which find none.
            log.split("\nARGS: ")
                .filter(|run| {
                    let first = run.lines().next().unwrap_or_default();
                    first.contains("falsify-report-guard-")
                })
                .filter(|run| {
                    run.lines()
                        .any(|l| l.starts_with("RAN target/release/old: "))
                })
                .count(),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_of_rust_the_binary_a_test_names_isn_t_built_from() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let why = format!(
        "the break in <0>: {OTHER_CRATE} isn't Rust a binary the test names is built from at HEAD"
    );
    judged(&(uncontrolled(&why), 0_usize), |leg| {
        leg.cli_on_main(&[])?;
        let unbuilt = "pub fn f() {}";
        let commit = leg.controlled(&[break_of(OTHER_CRATE, unbuilt, &marked(unbuilt))])?;
        Ok((
            leg.control_verdict(&[FAILS_ON_A_BROKEN_CLI], &[commit])?,
            leg.sources_under_breaks().len(),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_more_breaks_that_may_rebuild_a_binary_than_falsify_runs_before_it_installs_anything()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true, false), |leg| {
        leg.cli_on_main(&[])?;
        for i in 0..=MAX_REBUILDS {
            let to = format!("{CLI_AT_HEAD} \"{MARK} {i}\";");
            leg.controlled(&[break_of(CLI_MAIN, CLI_AT_HEAD, &to)])?;
        }
        let result = leg.against_base(&CONTROLLABLE)?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "falsify: {} commits carry a break of the Rust a binary a test runs is built \
                 from, and falsify rebuilds a binary for at most {MAX_REBUILDS}, guards' and \
                 controls' together.",
                MAX_REBUILDS + 1
            )),
            leg.log().contains("ARGS: install"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn controls_a_test_that_runs_a_rust_binary_on_a_branch_with_no_source_change() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = (Some(0), true, vec![Some(marked(CLI_AT_HEAD))]);
    judged(&expected, |leg| {
        leg.cli_on_main(&[(SOURCE, &format!("{V1}\n"))])?;
        leg.controlled(&[breaks_cli()])?;
        let after = leg.surviving(&[FAILS_ON_A_BROKEN_CLI])?;
        Ok((
            after.status,
            after
                .output
                .contains(&format!("  CONTROLLED {TEST} › caps\n")),
            leg.logged_under_breaks(CLI_SAID),
        ))
    })
}
