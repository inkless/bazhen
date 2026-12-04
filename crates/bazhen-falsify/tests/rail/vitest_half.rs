//! The vitest half, judged twice on fixtures alike: by `scripts/falsify.ts`, and by the rail
//! itself, as it judges by default. Each case asks the same of both, so while
//! `BZ_FALSIFY_VITEST_HALF=node` can still hand a run to node, a difference between them fails
//! here; a case of what node doesn't read, `Ported:`, runs through the rail alone. The cases are
//! `scripts/falsify.medium.test.ts`'s for a branch in a linked worktree, one that changes a
//! script, the Makefile or the standards corpus, one with new tests in two vitest projects, and a
//! run stopped on a signal.

use std::fmt::Debug;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use bazhen_test_signal::{Signal, signal};
use serde_json::Value;

use crate::fixture::{
    CONTROL, FALSIFY, Fx, Half, IN_PRODUCT, LIB, Outcome, RAIL, Result, SOURCE, TEST, lib_after,
    lines, mutant_of_b, stops_within, write,
};

const IMPORTS: &str = "import { v } from \"./x.ts\";\n";
const MOVED: &str = "packages/a/src/y.test.ts";
const THIRD: &str = "packages/a/src/z.test.ts";
const SCRIPT: &str = "scripts/x.ts";
/// A test call whose title falsify can't read.
const UNREADABLE: &str = "it(name, () => {});";
const REPORTER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/falsify-reporter.ts"
);

fn renamed() -> String {
    format!("Renamed: {TEST} › v -> {TEST} › caps")
}

fn moved_renamed() -> String {
    format!("Renamed: {TEST} › v -> {MOVED} › caps")
}

fn asks_control() -> String {
    format!("  Control: {TEST} › caps: <what you broke> -> <how it failed>")
}

/// One half's fixture, and what each of its runs said, for a failure to show.
pub(crate) struct Leg {
    pub(crate) fx: Fx,
    half: Half,
    said: Vec<String>,
}

impl Leg {
    /// Runs falsify with `args` through this leg's half.
    pub(crate) fn falsify(&mut self, args: &[&str], extra: &[(&str, &str)]) -> Result<Outcome> {
        let outcome = self.fx.falsify(self.half, args, extra)?;
        self.said.push(outcome.output.clone());
        Ok(outcome)
    }

    pub(crate) fn against_base(&mut self, extra: &[(&str, &str)]) -> Result<Outcome> {
        let base = self.fx.base.clone();
        self.falsify(&["--base", &base], extra)
    }

    pub(crate) fn log(&self) -> String {
        self.fx.stub_log()
    }

    /// git in the branch's worktree.
    pub(crate) fn git(&self, args: &[&str]) -> Result<String> {
        self.fx.git(&self.fx.linked, args)
    }

    /// Writes `text` to `file` in the branch's worktree.
    pub(crate) fn write(&self, file: &str, text: &str) -> Result<()> {
        write(&self.fx.linked, file, text)
    }

    pub(crate) fn head(&self, rev: &str) -> Result<String> {
        Ok(self.git(&["rev-parse", rev])?.trim().to_owned())
    }

    /// Rewrites the branch's commit so its test file has the base's test `v` as `call` instead.
    pub(crate) fn rename_test(&self, call: &str, trailer: Option<&str>) -> Result<()> {
        self.write(TEST, &format!("{IMPORTS}{call}\n"))?;
        self.git(&["add", TEST])?;
        self.amend(trailer)
    }

    /// Rewrites the branch's commit so the base's test `v` has left the test file for MOVED, which
    /// holds `moved`.
    fn move_test(&self, moved: &str, trailer: Option<&str>) -> Result<()> {
        self.write(TEST, IMPORTS)?;
        self.write(MOVED, moved)?;
        self.git(&["add", TEST, MOVED])?;
        self.amend(trailer)
    }

    fn amend(&self, trailer: Option<&str>) -> Result<()> {
        let mut args = vec!["commit", "--quiet", "--amend", "-m", "feat: v2"];
        if let Some(trailer) = trailer {
            args.extend(["-m", trailer]);
        }
        self.git(&args).map(drop)
    }

    /// Remakes the branch on a base whose test file is `base`, with one commit changing the
    /// source to `v = 2` and the test file to `head`.
    fn branch_on(&mut self, base: &str, head: &str) -> Result<()> {
        let at = self.fx.base.clone();
        self.git(&["reset", "--quiet", "--hard", &at])?;
        self.write(TEST, base)?;
        self.git(&["commit", "--quiet", "-am", "test: base"])?;
        self.fx.base = self.head("HEAD")?;
        self.write(SOURCE, "export const v = 2;\n")?;
        self.write(TEST, head)?;
        self.git(&["commit", "--quiet", "-am", "feat: v2"])
            .map(drop)
    }

    /// Whether git takes a file of the branch's diff for a rename.
    fn diff_renames(&self) -> Result<bool> {
        let base = self.fx.base.clone();
        Ok(self
            .git(&["diff", "--name-status", "-M", &base])?
            .lines()
            .any(|l| l.starts_with('R')))
    }

    /// `head`, then the `caps` test the branch adds to packages/a, which the stub reports.
    pub(crate) fn branch_test(&self, head: &str) -> Result<String> {
        let test = fs::read_to_string(self.fx.linked.join(TEST))?;
        let caps: Vec<&str> = test.lines().filter(|l| l.contains("\"caps\"")).collect();
        Ok(format!("{head}{}\n", caps.join("\n")))
    }

    /// Commits `source` as the base has it, then a change to it with `test`, and runs falsify
    /// against that first commit.
    fn change_script(
        &mut self,
        source: &str,
        test: (&str, &str),
        extra: &[(&str, &str)],
    ) -> Result<Outcome> {
        self.write(source, "export const s = 1;\n")?;
        self.git(&["add", source])?;
        self.git(&["commit", "--quiet", "-m", "feat: s1"])?;
        let base = self.head("HEAD")?;
        self.write(source, "export const s = 2;\n")?;
        self.write(test.0, test.1)?;
        self.git(&["add", source, test.0])?;
        self.git(&["commit", "--quiet", "-m", "feat: s2"])?;
        let stub = [("STUB_SOURCE", source), ("STUB_TEST", test.0)];
        self.falsify(&["--base", &base], &[&stub[..], extra].concat())
    }

    /// Commits `source` and its generated `output` on the base, then changes both, and each of
    /// `also`, and adds `test`, and runs falsify against the base with the stub showing the
    /// output and, as `ALSO <path>:`, each of `also`.
    fn change_generated(
        &mut self,
        source: &str,
        output: &str,
        test: (&str, &str),
        also: &[&str],
    ) -> Result<Outcome> {
        self.write(source, "export const g = 1;\n")?;
        self.write(output, "{\"generated\":1}\n")?;
        for path in also {
            self.write(path, "{\"also\":1}\n")?;
        }
        let mut add = vec!["add", source, output];
        add.extend(also);
        self.git(&add)?;
        self.git(&["commit", "--quiet", "-m", "feat: g1"])?;
        let base = self.head("HEAD")?;
        self.write(source, "export const g = 2;\n")?;
        self.write(output, "{\"generated\":2}\n")?;
        for path in also {
            self.write(path, "{\"also\":2}\n")?;
        }
        self.write(test.0, test.1)?;
        add.push(test.0);
        self.git(&add)?;
        self.git(&["commit", "--quiet", "-m", "feat: g2"])?;
        let also = also.join(" ");
        let mut stub = vec![("STUB_SOURCE", output), ("STUB_TEST", test.0)];
        if !also.is_empty() {
            stub.push(("STUB_ALSO", &also));
        }
        self.falsify(&["--base", &base], &stub)
    }
}

/// Runs `case` on a fixture of each half's own, and requires both to see `expected`.
pub(crate) fn alike<T: PartialEq + Debug>(
    expected: &T,
    case: impl Fn(&mut Leg) -> Result<T>,
) -> Result<()> {
    each(&[(Half::Node, expected), (Half::Rail, expected)], case)
}

/// Runs `case` on a fixture of each half's own, and requires each to see what `expected` gives
/// it, for a case where the halves differ by design.
fn each<T: PartialEq + Debug>(
    expected: &[(Half, &T)],
    case: impl Fn(&mut Leg) -> Result<T>,
) -> Result<()> {
    let mut seen = Vec::new();
    let mut said = Vec::new();
    for half in [Half::Node, Half::Rail] {
        let mut leg = Leg {
            fx: Fx::new()?,
            half,
            said: Vec::new(),
        };
        seen.push((half, case(&mut leg)?));
        said.push(format!("--- {half:?}\n{}", leg.said.join("--- again\n")));
    }
    let seen: Vec<(Half, &T)> = seen.iter().map(|(half, t)| (*half, t)).collect();
    assert_eq!(seen, expected, "{}", said.concat());
    Ok(())
}

/// Runs `case` through the rail alone, for what node's falsify doesn't read, and requires it to
/// see `expected`.
fn rail_only<T: PartialEq + Debug>(
    expected: &T,
    case: impl Fn(&mut Leg) -> Result<T>,
) -> Result<()> {
    let mut leg = Leg {
        fx: Fx::new()?,
        half: Half::Rail,
        said: Vec::new(),
    };
    let seen = case(&mut leg)?;
    assert_eq!(&seen, expected, "{}", leg.said.join("--- again\n"));
    Ok(())
}

/// Whether `text` holds each of `pieces`, each after the one before.
pub(crate) fn in_order(text: &str, pieces: &[&str]) -> bool {
    let mut rest = text;
    pieces.iter().all(|piece| {
        rest.find(piece).is_some_and(|at| {
            rest = rest.get(at + piece.len()..).unwrap_or_default();
            true
        })
    })
}

/// Whether `text` names a test `title` of a file: `› <title>`, at a word's end.
fn names_test(text: &str, title: &str) -> bool {
    let named = format!("› {title}");
    text.match_indices(&named).any(|(at, _)| {
        text.get(at + named.len()..)
            .and_then(|after| after.chars().next())
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'))
    })
}

/// The stub's `VITEST:` lines, without the reporters.
fn vitest_runs(log: &str) -> Vec<String> {
    log.lines()
        .filter(|l| l.starts_with("VITEST: "))
        .map(|l| l.split(" --reporter=").next().unwrap_or(l).to_owned())
        .collect()
}

pub(crate) fn leftovers_of(leg: &Leg) -> Result<Vec<String>> {
    leg.fx.leftovers()
}

// on a branch in a linked worktree

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_the_new_test_against_the_base_s_source_with_no_git_location_variables() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true, false, true, false, true, false), |leg| {
        let result = leg.against_base(&[])?;
        let log = leg.log();
        let git_vars = log.lines().any(|l| {
            ["GIT_DIR=", "GIT_INDEX_FILE=", "GIT_WORK_TREE="]
                .iter()
                .any(|v| l.starts_with(v))
        });
        Ok((
            result.status,
            result.output.contains("KILLED"),
            git_vars,
            log.contains("SOURCE: export const v = 1;"),
            log.contains("SOURCE: export const v = 2;"),
            log.contains("it(\"caps\""),
            log.contains("BUILD:"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_the_branch_s_worktree_clean_and_no_temporary_worktree_behind() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), String::new(), Vec::<String>::new()), |leg| {
        let status = leg.against_base(&[])?.status;
        Ok((
            status,
            leg.git(&["status", "--porcelain"])?,
            leftovers_of(leg)?,
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_falsify_the_run_starts_on_the_repository_it_is_judging_and_leaves_none_behind()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(
        &(Some(0), true, String::new(), Vec::<String>::new()),
        |leg| {
            let (command, half) = match leg.half {
                Half::Node => (format!("node {FALSIFY}"), ""),
                Half::Rail => (format!("{RAIL} falsify"), ""),
            };
            let base = leg.fx.base.clone();
            let result = leg.against_base(&[
                ("STUB_NEST", "1"),
                ("STUB_FALSIFY", &command),
                ("STUB_NESTED_HALF", half),
                ("STUB_BASE", &base),
            ])?;
            let nested = in_order(
                &leg.log(),
                &[
                    "falsify run is already judging this repository",
                    "NESTED EXIT 2",
                ],
            );
            Ok((
                result.status,
                nested,
                leg.git(&["status", "--porcelain"])?,
                leftovers_of(leg)?,
            ))
        },
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_when_the_new_test_passes_without_the_change() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, Vec::<String>::new()), |leg| {
        let result = leg.against_base(&[("STUB_STATUS", "passed")])?;
        Ok((
            result.status,
            result.output.contains("SURVIVED"),
            leftovers_of(leg)?,
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_out_a_test_a_renamed_trailer_names_only_while_its_block_is_the_base_s() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&((Some(0), true), (Some(1), true)), |leg| {
        let trailer = renamed();
        leg.rename_test("it(\"caps\", () => {});", Some(&trailer))?;
        let renamed = leg.against_base(&[("STUB_STATUS", "passed")])?;
        leg.rename_test("it(\"caps\", () => void v);", Some(&trailer))?;
        let rewritten = leg.against_base(&[("STUB_STATUS", "passed")])?;
        Ok((
            (
                renamed.status,
                renamed.output.contains(&format!(
                    "RENAMED {TEST} › caps (was {TEST} › v), not judged"
                )),
            ),
            (
                rewritten.status,
                in_order(
                    &rewritten.output,
                    &[
                        &format!("{trailer} doesn't apply ("),
                        "\"caps\" isn't \"v\" with only its title changed)",
                        "SURVIVED",
                    ],
                ),
            ),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_a_test_a_renamed_trailer_names_by_its_titles_alone_saying_it_names_no_file() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true), |leg| {
        leg.rename_test("it(\"caps\", () => {});", Some("Renamed: v -> caps"))?;
        let result = leg.against_base(&[("STUB_STATUS", "passed")])?;
        Ok((
            result.status,
            in_order(
                &result.output,
                &[
                    "Renamed: v -> caps doesn't apply (it names no file",
                    "SURVIVED",
                ],
            ),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_the_renamed_trailer_a_surviving_test_needs_when_it_is_the_base_s_under_a_new_title()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true), |leg| {
        leg.rename_test("it(\"caps\", () => {});", None)?;
        let result = leg.against_base(&[("STUB_STATUS", "passed")])?;
        Ok((
            result.status,
            in_order(
                &result.output,
                &["SURVIVED", &format!("\n  {}\n", renamed())],
            ),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_out_a_test_a_renamed_trailer_moves_to_another_file_only_while_its_block_is_the_base_s()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&((Some(0), true), (Some(1), true)), |leg| {
        let trailer = moved_renamed();
        let stub = [("STUB_STATUS", "passed"), ("STUB_TEST", MOVED)];
        leg.move_test(
            &format!("{IMPORTS}it(\"caps\", () => {{}});\n"),
            Some(&trailer),
        )?;
        let moved = leg.against_base(&stub)?;
        leg.move_test(
            &format!("{IMPORTS}it(\"caps\", () => void v);\n"),
            Some(&trailer),
        )?;
        let rewritten = leg.against_base(&stub)?;
        Ok((
            (
                moved.status,
                moved.output.contains(&format!(
                    "RENAMED {MOVED} › caps (was {TEST} › v), not judged"
                )),
            ),
            (
                rewritten.status,
                in_order(
                    &rewritten.output,
                    &[
                        &format!("{trailer} doesn't apply ("),
                        &format!("SURVIVED {MOVED} › caps"),
                    ],
                ),
            ),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_the_renamed_trailer_an_invalid_test_needs_not_a_control_when_it_is_a_base_test_moved_from_another_file()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, false), |leg| {
        leg.move_test("it(\"caps\", () => {});\n", None)?;
        let result = leg.against_base(&[("STUB_STATUS", "passed"), ("STUB_TEST", MOVED)])?;
        Ok((
            result.status,
            in_order(
                &result.output,
                &[
                    &format!("INVALID  {MOVED} › caps"),
                    &format!("\n  {}\n", moved_renamed()),
                ],
            ),
            result.output.contains(&format!("Control: {MOVED} › caps:")),
        ))
    })
}

/// A test of the base's that every case below keeps, so git takes the file for one renamed.
fn kept() -> String {
    lines(&[
        "it(\"keeps\", () => {",
        "  expect(v).toBe(1);",
        "  expect(v).not.toBe(0);",
        "});",
    ])
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_out_a_test_renamed_in_a_test_file_git_sees_as_renamed_named_by_both_its_paths()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(true, (Some(0), true), true, (Some(1), true)), |leg| {
        let kept = kept();
        let trailer = moved_renamed();
        let stub = [("STUB_STATUS", "passed"), ("STUB_TEST", MOVED)];
        let both = format!("{IMPORTS}{kept}it(\"v\", () => {{}});\n");
        leg.branch_on(&both, &both)?;
        leg.git(&["mv", TEST, MOVED])?;
        leg.write(
            MOVED,
            &format!("{IMPORTS}{kept}it(\"caps\", () => {{}});\n"),
        )?;
        leg.git(&["add", MOVED])?;
        leg.amend(Some(&trailer))?;
        let taken_as_moved = leg.diff_renames()?;
        let renamed = leg.against_base(&stub)?;
        leg.write(
            MOVED,
            &format!("{IMPORTS}{kept}it(\"v\", () => {{}});\nit(\"caps\", () => {{}});\n"),
        )?;
        leg.git(&[
            "commit", "--quiet", "--amend", "-am", "feat: v2", "-m", &trailer,
        ])?;
        let still_taken_as_moved = leg.diff_renames()?;
        let copied = leg.against_base(&stub)?;
        Ok((
            taken_as_moved,
            (
                renamed.status,
                renamed.output.contains(&format!(
                    "RENAMED {MOVED} › caps (was {TEST} › v), not judged"
                )),
            ),
            still_taken_as_moved,
            (
                copied.status,
                copied
                    .output
                    .contains(&format!("HEAD still has a test \"v\" in {MOVED}")),
            ),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_both_copies_when_two_trailers_move_one_base_test_into_two_files() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true), |leg| {
        leg.move_test(&format!("{IMPORTS}it(\"caps\", () => {{}});\n"), None)?;
        leg.write(THIRD, &format!("{IMPORTS}it(\"caps\", () => {{}});\n"))?;
        leg.git(&["add", THIRD])?;
        let to_moved = moved_renamed();
        let to_third = format!("Renamed: {TEST} › v -> {THIRD} › caps");
        leg.git(&[
            "commit", "--quiet", "--amend", "-m", "feat: v2", "-m", &to_moved, "-m", &to_third,
        ])?;
        let twice = format!("{TEST} › v is named the old test of more than one test");
        let result = leg.against_base(&[("STUB_STATUS", "passed"), ("STUB_EACH", "1")])?;
        Ok((
            result.status,
            in_order(
                &result.output,
                &[
                    &format!("{to_moved} doesn't apply ({twice})"),
                    &format!("{to_third} doesn't apply ({twice})"),
                    &format!("SURVIVED {MOVED} › caps"),
                    &format!("SURVIVED {THIRD} › caps"),
                ],
            ),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_a_test_moved_out_of_a_file_named_by_another_spelling_of_its_path() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(true, Some(1), true), |leg| {
        let kept = kept();
        let both = format!("{IMPORTS}{kept}it(\"v\", () => {{}});\n");
        leg.branch_on(&both, &both)?;
        leg.git(&["mv", TEST, MOVED])?;
        leg.write(THIRD, &format!("{IMPORTS}it(\"v\", () => {{}});\n"))?;
        leg.git(&["add", THIRD])?;
        let aliased = format!("Renamed: ./{TEST} › v -> {THIRD} › v");
        leg.amend(Some(&aliased))?;
        let renames = leg.diff_renames()?;
        let result = leg.against_base(&[("STUB_STATUS", "passed"), ("STUB_TEST", THIRD)])?;
        Ok((
            renames,
            result.status,
            result.output.contains(&format!(
                "{aliased} doesn't apply (./{TEST} isn't the base path of a .test.ts file the \
                 branch changed)"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_a_test_moved_out_of_a_tsx_test_file_whose_tests_falsify_can_t_read() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(true, Some(1), true), |leg| {
        let tsx = "packages/a/src/w.test.tsx";
        let view = lines(&[
            "const a = <p>{v}</p>;",
            "const b = <b>{v}</b>;",
            "const c = <i>{v}</i>;",
        ]);
        let at = leg.fx.base.clone();
        leg.git(&["reset", "--quiet", "--hard", &at])?;
        leg.write(tsx, &format!("{IMPORTS}{view}it(\"caps\", () => {{}});\n"))?;
        leg.git(&["add", tsx])?;
        leg.git(&["commit", "--quiet", "-m", "test: base"])?;
        leg.fx.base = leg.head("HEAD")?;
        leg.git(&["rm", "--quiet", tsx])?;
        leg.write(SOURCE, "export const v = 2;\n")?;
        leg.write(MOVED, &format!("{IMPORTS}it(\"caps\", () => {{}});\n"))?;
        leg.git(&["add", SOURCE, MOVED])?;
        let from_tsx = format!("Renamed: {tsx} › caps -> {MOVED} › caps");
        leg.git(&["commit", "--quiet", "-m", "feat: v2", "-m", &from_tsx])?;
        let base = leg.fx.base.clone();
        let deleted = leg
            .git(&["diff", "--name-status", "-M", &base])?
            .lines()
            .any(|l| l.starts_with("D\t") && l.ends_with("w.test.tsx"));
        let result = leg.against_base(&[("STUB_STATUS", "passed"), ("STUB_TEST", MOVED)])?;
        Ok((
            deleted,
            result.status,
            result.output.contains(&format!(
                "{from_tsx} doesn't apply ({tsx} isn't the base path of a .test.ts file the \
                 branch changed)"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_a_test_added_to_a_tsx_test_file_git_renamed_to_ts_whose_base_jsx_fakes_its_call()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(true, Some(1), true), |leg| {
        let tsx = "packages/a/src/w.test.tsx";
        let ts = "packages/a/src/w.test.ts";
        let shared = lines(&[
            "const a = v + 1;",
            "const b = v + 2;",
            "const c = v + 3;",
            "const d = v + 4;",
            "const e = v + 5;",
            "const f = v + 6;",
            "const g = v + 7;",
            "const h = v + 8;",
        ]);
        let at = leg.fx.base.clone();
        leg.git(&["reset", "--quiet", "--hard", &at])?;
        leg.write(
            tsx,
            &format!(
                "{IMPORTS}{shared}it(\"renders\", () => {{\n  render(<p>it(\"caps\", () => \
                 {{}})</p>, <b>x</b>);\n}});\n"
            ),
        )?;
        leg.git(&["add", tsx])?;
        leg.git(&["commit", "--quiet", "-m", "test: base"])?;
        leg.fx.base = leg.head("HEAD")?;
        leg.git(&["mv", tsx, ts])?;
        leg.write(
            ts,
            &format!("{IMPORTS}{shared}it(\"renders\", () => {{}});\nit(\"caps\", () => {{}});\n"),
        )?;
        leg.write(SOURCE, "export const v = 2;\n")?;
        leg.git(&["add", SOURCE, ts])?;
        leg.git(&["commit", "--quiet", "-m", "feat: v2"])?;
        let base = leg.fx.base.clone();
        let renamed = leg
            .git(&["diff", "--name-status", "-M", &base])?
            .lines()
            .any(|l| l.starts_with('R') && l.ends_with("w.test.tsx\tpackages/a/src/w.test.ts"));
        let result = leg.against_base(&[("STUB_STATUS", "passed"), ("STUB_TEST", ts)])?;
        Ok((
            renamed,
            result.status,
            result.output.contains(&format!(
                "falsify: {ts}: falsify reads tests only from .ts, .mts and .cts files, and its \
                 base copy is {tsx}, so its new tests count"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_only_the_test_a_branch_adds_not_an_unchanged_one_the_diff_reads_as_removed_and_added()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(true, Some(0), false), |leg| {
        let moved = lines(&["it(\"v\", () => {", "  expect(v).toBe(1);", "});"]);
        let block = lines(&[
            "describe(\"block\", () => {",
            "  it(\"stays\", () => {",
            "    expect(v).toBe(1);",
            "    expect(v).not.toBe(2);",
            "  });",
            "});",
        ]);
        leg.branch_on(
            &format!("{IMPORTS}{block}{moved}"),
            &format!("{IMPORTS}{moved}{block}it(\"caps\", () => {{}});\n"),
        )?;
        let base = leg.fx.base.clone();
        let readded = leg
            .git(&["diff", &base, "--", TEST])?
            .lines()
            .any(|l| l.starts_with("+it(\"v\""));
        let result = leg.against_base(&[])?;
        Ok((
            readded,
            result.status,
            names_test(&result.output, "v") || names_test(&result.output, "stays"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_the_title_of_a_chained_test_call_that_the_formatter_wrapped_onto_its_next_line()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true), |leg| {
        leg.rename_test(
            &lines(&[
                "it(\"v\", () => {});",
                "it.runIf(true)(",
                "  \"caps\",",
                "  () => {},",
                ");",
            ]),
            None,
        )?;
        let result = leg.against_base(&[])?;
        Ok((
            result.status,
            result.output.contains(&format!("KILLED   {TEST} › caps")),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_on_a_new_rust_test_until_a_control_names_it_by_its_full_path() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, Some(1), Some(0)), |leg| {
        leg.fx.add_rust_tests(&["tests::reads_a_frame"])?;
        let before = leg.against_base(&[])?;
        let control =
            |fx: &Fx, line: &str| fx.commit(&["--allow-empty", "-m", "test: control", "-m", line]);
        control(&leg.fx, "Control: reads_a_frame: x -> y")?;
        let bare_name = leg.against_base(&[])?.status;
        control(&leg.fx, "Control: tests::reads_a_frame: x -> y")?;
        let named = leg.against_base(&[])?.status;
        Ok((
            before.status,
            before.output.contains("Control: tests::reads_a_frame:"),
            bare_name,
            named,
        ))
    })
}

/// A test file main has and the branch deletes, whose test `gone` a `Ported:` trailer can name.
const PORTED_FROM: &str = "tests/holder/gone.test.ts";
/// The package a holder test's port goes to.
const HOLDER: &str = "bazhen-holder";

impl Leg {
    /// Gives main `PORTED_FROM`, then has the branch delete it and add the Rust test
    /// `tests::reads_a_frame` in `HOLDER`, with the Cargo workspace it lists in, so the branch
    /// changes Rust.
    fn ported_branch(&mut self) -> Result<()> {
        self.ported_branch_of(&[PORTED_FROM], &["tests::reads_a_frame"])
    }

    /// Gives main each of `files`, each with one test, `gone`, then has the branch delete them
    /// and add the Rust tests `rust`, in `HOLDER`.
    fn ported_branch_of(&mut self, files: &[&str], rust: &[&str]) -> Result<()> {
        let repo = self.fx.repo.clone();
        for file in files {
            write(
                &repo,
                file,
                &format!("{IMPORTS}it(\"gone\", () => {{ v; }});\n"),
            )?;
            self.fx.git(&repo, &["add", file])?;
        }
        self.fx
            .git(&repo, &["commit", "--quiet", "-m", "test: gone"])?;
        self.fx
            .git(&repo, &["rev-parse", "HEAD"])?
            .trim()
            .clone_into(&mut self.fx.base);
        self.git(&["rebase", "--quiet", "main"])?;
        for file in files {
            self.git(&["rm", "--quiet", file])?;
        }
        self.fx.commit(&["-m", "test: drop gone"])?;
        write(&self.fx.linked, "rust-package.txt", HOLDER)?;
        self.git(&["add", "rust-package.txt"])?;
        self.fx.add_rust_tests(rust)
    }

    /// Runs port-cover on the branch against the base.
    fn port_cover(&mut self) -> Result<Outcome> {
        let base = self.fx.base.clone();
        self.falsify(&["--port-cover", "--base", &base], &[])
    }

    fn trailer(&self, line: &str) -> Result<()> {
        self.fx
            .commit(&["--allow-empty", "-m", "test: port", "-m", line])
    }

    /// Gives main the holder's crate, `crates/x`, whose `b` the holder test `gone` runs, and
    /// `PORTED_FROM` holding `ts`, its tests; then has the branch port `gone` to `to`, with the Rust
    /// test `PORTED_TO` in a test file of the crate's own, the mutant `ZERO` of `b` and these
    /// `marker|test|panic location` kills, changing tests only.
    fn cover_branch(&mut self, ts: &str, to: &str, kills: &[&str]) -> Result<()> {
        self.cover_branch_running(ts, to, kills, Some(&format!("{LIB}:{B_LINE}\n")))
    }

    /// As `cover_branch`, with the holder's coverage build leaving a profile of the `file:line`s
    /// `covered` names, or, with `None`, no profile.
    fn cover_branch_running(
        &mut self,
        ts: &str,
        to: &str,
        kills: &[&str],
        covered: Option<&str>,
    ) -> Result<()> {
        let repo = self.fx.repo.clone();
        let mut on_main = vec![
            ("Cargo.toml", "[workspace]\n".to_owned()),
            (
                "crates/x/Cargo.toml",
                format!("[package]\nname = \"{HOLDER}\"\n"),
            ),
            (LIB, lib_after()),
            ("metadata.json", HOLDER_METADATA.to_owned()),
            (PORTED_FROM, format!("{IMPORTS}{ts}")),
        ];
        if let Some(covered) = covered {
            on_main.push(("covered.txt", covered.to_owned()));
        }
        for (file, text) in &on_main {
            write(&repo, file, text)?;
            self.fx.git(&repo, &["add", file])?;
        }
        self.fx
            .git(&repo, &["commit", "--quiet", "-m", "build: holder"])?;
        self.fx
            .git(&repo, &["rev-parse", "HEAD"])?
            .trim()
            .clone_into(&mut self.fx.base);
        self.git(&["rebase", "--quiet", "main"])?;
        self.git(&["rm", "--quiet", PORTED_FROM])?;
        let on_branch = [
            (
                PORTED_RUST,
                "#[test]\nfn reads_a_frame() {\n    assert_eq!(2, 2);\n}\n".to_owned(),
            ),
            ("rust-tests.txt", lines(&[PORTED_TO])),
            ("rust-package.txt", HOLDER.to_owned()),
            (
                "mutants.json",
                Value::from(vec![mutant_of_b(ZERO)]).to_string(),
            ),
            ("kills.txt", lines(kills)),
        ];
        for (file, text) in &on_branch {
            self.write(file, text)?;
            self.git(&["add", file])?;
        }
        self.fx.commit(&[
            "-m",
            "test: port gone",
            "-m",
            &format!("Ported: {PORTED_FROM} › gone -> {HOLDER} › {to}"),
        ])
    }

    /// Runs port-cover on the branch against the base, with the toolchain of stubs, its holder
    /// test `gone` passing, but failing where a file under crates/ holds what `STUB_FAIL_IF` in
    /// `extra` names, and `extra` after.
    fn port_cover_with(&mut self, extra: &[(&str, &str)]) -> Result<Outcome> {
        let base = self.fx.base.clone();
        let toolchain = self.fx.cover_toolchain()?;
        let mut env: Vec<(&str, &str)> = toolchain.iter().map(|(k, v)| (*k, v.as_str())).collect();
        env.extend([
            ("STUB_EACH", "1"),
            ("STUB_TITLE", "gone"),
            ("STUB_STATUS", "passed"),
            ("STUB_FAIL_IN", "crates"),
        ]);
        env.extend(extra);
        self.falsify(&["--port-cover", "--base", &base], &env)
    }
}

/// The base's holder tests in the cases that take port-cover past its first checks: one, `gone`,
/// that runs `b`.
const GONE: &str = "it(\"gone\", () => { v; });\n";
/// The Rust test those cases port it to, and the file at HEAD it is in, all of it test code.
const PORTED_TO: &str = "tests::reads_a_frame";
const PORTED_RUST: &str = "crates/x/tests/ported.rs";
/// A panic on the Rust test's own assertion.
const PORTED_ASSERTION: &str = "crates/x/tests/ported.rs:3:5";
/// The mutant of `b` those cases have, and the line of `b` it is on, which `gone` runs.
const ZERO: &str = "replace b -> u8 with 0";
const B_LINE: u32 = 5;
/// `cargo metadata --no-deps` of the holder's crate, `crates/x`, built from nothing else.
const HOLDER_METADATA: &str = r#"{"packages":[{"name":"bazhen-holder","manifest_path":"@ROOT@/crates/x/Cargo.toml","dependencies":[],"targets":[{"name":"bazhen-holder","kind":["bin"]}]}]}"#;

/// A kill of the Rust test by the mutant `ZERO`, failing at `at`.
fn zero_kills_at(at: &str) -> String {
    format!("MUTATED|{PORTED_TO}|{at}")
}

/// The pair those cases make, as port-cover's line of its verdict names it.
const PAIR: &str = "bazhen-holder › tests::reads_a_frame (from tests/holder/gone.test.ts › gone)";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_rust_test_unjudged_once_a_ported_trailer_names_the_typescript_test_it_replaces()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, Some(0), true), |leg| {
        leg.ported_branch()?;
        let before = leg.against_base(&[])?;
        leg.trailer(&format!(
            "Ported: {PORTED_FROM} › gone -> {HOLDER} › tests::reads_a_frame"
        ))?;
        let after = leg.against_base(&[])?;
        Ok((
            before.status,
            before.output.contains("Control: tests::reads_a_frame:"),
            after.status,
            after.output.contains(&format!(
                "falsify: PORTED {HOLDER} › tests::reads_a_frame (from {PORTED_FROM} › gone), not \
                 judged: port-cover checks it\n"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_the_rust_test_of_a_ported_trailer_that_doesn_t_apply_and_says_why() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, true), |leg| {
        leg.ported_branch()?;
        let no_such_test = format!("{PORTED_FROM} › missing -> {HOLDER} › tests::reads_a_frame");
        leg.trailer(&format!("Ported: {no_such_test}"))?;
        let result = leg.against_base(&[])?;
        Ok((
            result.status,
            result.output.contains("Control: tests::reads_a_frame:"),
            result.output.contains(&format!(
                "falsify: Ported: {no_such_test} doesn't apply (the base has no test \"missing\" \
                 in {PORTED_FROM}), so its Rust test, if new, is judged\n"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_on_an_invalid_test_until_a_commit_on_the_branch_records_a_control_naming_it() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, Some(1), Some(0)), |leg| {
        let skipped = [("STUB_STATUS", "skipped")];
        let before = leg.against_base(&skipped)?;
        let another = format!("Control: {TEST} › caps twice: return v = 1 -> expected 2, got 1");
        leg.fx
            .commit(&["--allow-empty", "-m", "test: another", "-m", &another])?;
        let naming_another = leg.against_base(&skipped)?.status;
        leg.fx
            .commit(&["--allow-empty", "-m", "test: control", "-m", CONTROL])?;
        leg.fx.commit(&["--allow-empty", "-m", "chore: later"])?;
        let after = leg.against_base(&skipped)?.status;
        Ok((
            before.status,
            before.output.contains(&format!("\n{}\n", asks_control())),
            naming_another,
            after,
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_a_control_for_another_new_test_in_the_file_as_none_for_one_whose_title_it_couldn_t_read()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true), |leg| {
        let call = leg.branch_test(&format!("{UNREADABLE}\n"))?;
        leg.rename_test(&call, Some(CONTROL))?;
        let result = leg.against_base(&[])?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "\n  Control: {TEST} › <the test's title>: <what you broke> -> <how it failed>\n"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn defaults_to_the_merge_base_with_main_ignoring_commits_main_gained_since() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true), |leg| {
        write(&leg.fx.repo, SOURCE, "export const v = 3;\n")?;
        leg.fx
            .git(&leg.fx.repo, &["commit", "--quiet", "-am", "feat: v3"])?;
        let status = leg.falsify(&[], &[])?.status;
        Ok((status, leg.log().contains("SOURCE: export const v = 1;")))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn falls_back_to_an_online_install_when_the_offline_one_fails() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true), |leg| {
        let status = leg.against_base(&[("STUB_FAIL_OFFLINE", "1")])?.status;
        Ok((status, leg.log().contains("--prefer-offline")))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn prints_the_end_of_what_each_failed_install_attempt_said() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, true, false), |leg| {
        let result = leg.against_base(&[("STUB_FAIL_INSTALL", "1")])?;
        Ok((
            result.status,
            result.output.contains("pnpm --offline line 25"),
            result.output.contains("pnpm --prefer-offline line 25"),
            result.output.contains("pnpm --offline line 1\n"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_the_dependencies_builds_the_install_ignored_before_any_test_so_a_passing_test_survives()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(
        &(
            Some(1),
            true,
            vec!["ARGS: install", "ARGS: rebuild", "VITEST:"],
        ),
        |leg| {
            let result = leg.against_base(&[("STUB_STATUS", "passed")])?;
            let steps = leg
                .log()
                .lines()
                .filter_map(|l| {
                    ["ARGS: install", "ARGS: rebuild", "VITEST:"]
                        .into_iter()
                        .find(|step| {
                            l.strip_prefix(step).is_some_and(|rest| {
                                step.ends_with(':') || rest.is_empty() || rest.starts_with(' ')
                            })
                        })
                })
                .collect::<Vec<_>>();
            Ok((
                result.status,
                result.output.contains(&format!("SURVIVED {TEST} › caps")),
                steps,
            ))
        },
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_nothing_naming_allow_builds_and_what_pnpm_said_when_the_dependencies_builds_fail()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(
        &(
            Some(1),
            true,
            true,
            false,
            false,
            false,
            Vec::<String>::new(),
        ),
        |leg| {
            let result = leg.against_base(&[("STUB_FAIL_REBUILD", "1")])?;
            let out = &result.output;
            let named = out.lines().any(|l| {
                l.split_once("`pnpm rebuild`")
                    .is_some_and(|(_, after)| after.contains("allowBuilds"))
            });
            Ok((
                result.status,
                out.contains("Ignored build scripts: stub-dep@1.0.0"),
                named,
                out.contains("run `pnpm install`"),
                ["KILLED", "SURVIVED", "INVALID"]
                    .iter()
                    .any(|v| out.contains(v)),
                leg.log().contains("VITEST:"),
                leftovers_of(leg)?,
            ))
        },
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn prints_under_a_failed_test_the_first_line_of_what_failed_it() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true), |leg| {
        let result = leg.against_base(&[(
            "STUB_FAILURE",
            "AssertionError: expected 1 to be 2\\n    at x.test.ts:3",
        )])?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "KILLED   {TEST} › caps\n           failed: AssertionError: expected 1 to be 2\n"
            )),
        ))
    })
}

/// Why a run stopped at a cap of 1 s left no report.
const TIMED_OUT: &str = "it timed out after 1 s, falsify's cap on one vitest run";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_a_vitest_run_stopped_at_falsify_s_cap_left_no_report_and_what_it_printed() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, true, true, Vec::<String>::new()), |leg| {
        let result = leg.against_base(&[
            ("STUB_HANG_VITEST", "1"),
            ("FALSIFY_VITEST_TIMEOUT_MS", "1000"),
        ])?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "falsify: the unit run (1 file) left no report: {TIMED_OUT}. The end of what it \
                 printed:\n  stub vitest: still running\n"
            )),
            result.output.contains(&format!(
                "INVALID  {TEST} › caps (no report from the unit run: {TIMED_OUT})"
            )),
            result.output.contains(&asks_control()),
            leftovers_of(leg)?,
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_the_tests_a_run_stopped_at_the_cap_finished_from_the_reporter_beside_falsify()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let reporter = PathBuf::from(REPORTER).canonicalize()?;
    let expected = (
        Some(1),
        true,
        true,
        true,
        vec![format!(
            "  Control: {TEST} › hangs: <what you broke> -> <how it failed>"
        )],
        true,
        Vec::<String>::new(),
    );
    alike(&expected, |leg| {
        leg.write(
            TEST,
            "import { v } from \"./x.ts\";\nit(\"v\", () => {});\nit(\"caps\", () => {});\n\
             it(\"hangs\", () => {});\n",
        )?;
        leg.git(&["add", TEST])?;
        leg.amend(None)?;
        let result = leg.against_base(&[
            ("STUB_HANG_VITEST", "1"),
            ("STUB_RECORD", "1"),
            ("FALSIFY_VITEST_TIMEOUT_MS", "1000"),
        ])?;
        let out = &result.output;
        Ok((
            result.status,
            out.contains(&format!(
                "falsify: the unit run (1 file) left no report: {TIMED_OUT}. 1 of the 2 tests it \
                 collected finished, and are judged from what falsify's reporter recorded as \
                 each ended. The end of what it printed:\n"
            )),
            out.contains(&format!(
                "KILLED   {TEST} › caps\n           failed: AssertionError: expected 1 to be 2\n"
            )),
            out.contains(&format!(
                "INVALID  {TEST} › hangs (no report from the unit run: {TIMED_OUT})"
            )),
            out.lines()
                .filter(|l| l.starts_with("  Control: "))
                .map(str::to_owned)
                .collect::<Vec<_>>(),
            leg.log().contains(&format!(
                "--reporter={} --reporter=json",
                reporter.display()
            )),
            leftovers_of(leg)?,
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_a_vitest_run_exited_with_a_code_and_no_report_with_the_end_of_what_it_printed() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, true, false, true, true), |leg| {
        let result = leg.against_base(&[("STUB_VITEST_EXIT", "2")])?;
        let out = &result.output;
        Ok((
            result.status,
            out.contains(
                "falsify: the unit run (1 file) left no report: it exited with code 2. The end of \
                 what it printed:\n  stub vitest line 8\n",
            ),
            out.contains(
                "  stub vitest line 25\n  stub vitest: 1 project failed to start\n  Error: global \
                 setup failed\n",
            ),
            out.contains("stub vitest line 7\n"),
            out.contains(&format!(
                "INVALID  {TEST} › caps (no report from the unit run: it exited with code 2)"
            )),
            out.contains(&asks_control()),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_why_a_vitest_run_that_exited_0_left_no_usable_report() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let modes = [
        ("none", "it wrote no report", "  stub vitest: done"),
        ("garbage", "its report isn't JSON", "  (nothing)"),
        ("wrong", "its report isn't a vitest report", "  (nothing)"),
        ("dir", "its report couldn't be read (EISDIR)", "  (nothing)"),
    ];
    let expected: Vec<_> = modes
        .iter()
        .map(|(mode, ..)| (*mode, Some(1), true, true, true))
        .collect();
    alike(&expected, |leg| {
        modes
            .iter()
            .map(|(mode, why, said)| {
                let result = leg.against_base(&[("STUB_VITEST_REPORT", mode)])?;
                let out = &result.output;
                Ok((
                    *mode,
                    result.status,
                    out.contains(&format!(
                        "falsify: the unit run (1 file) left no report: {why}. The end of what it \
                         printed:\n{said}\n"
                    )),
                    out.contains(&format!(
                        "INVALID  {TEST} › caps (no report from the unit run: {why})"
                    )),
                    out.contains(&asks_control()),
                ))
            })
            .collect()
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_a_verdict_another_project_s_report_gives_a_file_off_its_no_report_run_s_line() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true, true), |leg| {
        let result = leg.against_base(&[("STUB_ALSO_PROJECT", "medium")])?;
        Ok((
            result.status,
            result
                .output
                .contains("falsify: the medium run (1 file) left no report"),
            result.output.contains(&format!("KILLED   {TEST} › caps\n")),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn passes_a_test_of_a_run_that_left_no_report_only_once_a_control_names_it() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, true, Some(0)), |leg| {
        let none = [("STUB_VITEST_REPORT", "none")];
        let before = leg.against_base(&none)?;
        leg.fx
            .commit(&["--allow-empty", "-m", "test: control", "-m", CONTROL])?;
        let after = leg.against_base(&none)?.status;
        Ok((
            before.status,
            before.output.contains(&format!("{}\n", asks_control())),
            before
                .output
                .contains("(no report from the unit run: it wrote no report)"),
            after,
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn sweeps_a_stale_worktree_whose_pid_is_dead_and_keeps_one_whose_pid_is_alive() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true, false, true), |leg| {
        let locked = |name: &str, pid: u32| -> Result<PathBuf> {
            let path = leg.fx.root.join(name);
            let at = path.to_string_lossy().into_owned();
            leg.fx.git(
                &leg.fx.repo,
                &["worktree", "add", "--quiet", "--detach", &at],
            )?;
            let reason = format!("bz-falsify pid={pid}");
            leg.fx.git(
                &leg.fx.repo,
                &["worktree", "lock", "--reason", &reason, &at],
            )?;
            Ok(path)
        };
        let dead = locked("bz-falsify-dead", 999_999)?;
        let live = locked("bz-falsify-live", std::process::id())?;
        let status = leg.against_base(&[])?.status;
        let listed = leg.fx.falsify_worktrees()?;
        let only_live = listed == [format!("worktree {}", live.display())];
        Ok((status, only_live, dead.exists(), live.exists()))
    })
}

// on a branch that changes a script

/// A new test of scripts/x.ts.
fn script_test(leg: &Leg) -> Result<(&'static str, String)> {
    Ok((
        "scripts/x.test.ts",
        leg.branch_test("import { s } from \"./x.ts\";\n")?,
    ))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_the_script_s_new_test_against_the_base_s_script() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true, true), |leg| {
        let (path, text) = script_test(leg)?;
        let result = leg.change_script(SCRIPT, (path, &text), &[])?;
        Ok((
            result.status,
            result.output.contains("KILLED   scripts/x.test.ts › caps"),
            leg.log().contains("SOURCE: export const s = 1;"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_when_the_script_s_new_test_passes_without_the_change() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true), |leg| {
        let (path, text) = script_test(leg)?;
        let result = leg.change_script(SCRIPT, (path, &text), &[("STUB_STATUS", "passed")])?;
        Ok((
            result.status,
            result.output.contains("SURVIVED scripts/x.test.ts › caps"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_a_control_for_a_passing_test_that_imports_no_script_the_branch_changed() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, Some(1), Some(0)), |leg| {
        let path = "scripts/y.test.ts";
        let text = leg.branch_test("")?;
        let passed = [("STUB_STATUS", "passed")];
        let before = leg.change_script(SCRIPT, (path, &text), &passed)?;
        let base = leg.head("HEAD~1")?;
        let again = |leg: &mut Leg| -> Result<Option<i32>> {
            let stub = [
                ("STUB_SOURCE", SCRIPT),
                ("STUB_TEST", path),
                ("STUB_STATUS", "passed"),
            ];
            Ok(leg.falsify(&["--base", &base], &stub)?.status)
        };
        leg.fx
            .commit(&["--allow-empty", "-m", "test: control", "-m", CONTROL])?;
        let naming_another_file = again(leg)?;
        let naming = format!("Control: {path} › caps: return s = 1 -> expected 2, got 1");
        leg.fx
            .commit(&["--allow-empty", "-m", "test: control", "-m", &naming])?;
        Ok((
            before.status,
            before
                .output
                .contains("(passed; unrelated to the source change)"),
            naming_another_file,
            again(leg)?,
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reverts_a_generator_s_committed_output_with_it_so_a_test_reading_the_output_sees_the_base_s()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true, true), |leg| {
        let test = "scripts/lint-config.medium.test.ts";
        let body = leg.branch_test("import { g } from \"./lint-config.ts\";\n")?;
        let result = leg.change_generated(
            "scripts/lint-config.ts",
            ".oxlintrc.json",
            (test, &body),
            &[],
        )?;
        Ok((
            result.status,
            result.output.contains(&format!("KILLED   {test} › caps")),
            leg.log().contains("SOURCE: {\"generated\":1}"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reverts_the_fixtures_typescript_writes_with_their_writer_and_not_the_api_s_or_the_holder_s_which_rust_writes()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true, true, true, false, true, false), |leg| {
        let test = "scripts/number-fixtures.test.ts";
        let api = "packages/protocol/fixtures/api/HolderOk.json";
        let holder = "packages/protocol/fixtures/holder/1.4/frames.json";
        let body = leg.branch_test("import { g } from \"./number-fixtures.ts\";\n")?;
        let result = leg.change_generated(
            "scripts/number-fixtures.ts",
            "packages/protocol/fixtures/numbers/cases.json",
            (test, &body),
            &[api, holder],
        )?;
        let log = leg.log();
        Ok((
            result.status,
            result.output.contains(&format!("KILLED   {test} › caps")),
            log.contains("SOURCE: {\"generated\":1}"),
            log.contains(&format!("ALSO {api}: {{\"also\":2}}")),
            log.contains(&format!("ALSO {api}: {{\"also\":1}}")),
            log.contains(&format!("ALSO {holder}: {{\"also\":2}}")),
            log.contains(&format!("ALSO {holder}: {{\"also\":1}}")),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_a_change_to_falsify_ts_by_reverting_it_so_a_test_that_only_runs_it_can_survive()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, true), |leg| {
        let path = "scripts/falsify.medium.test.ts";
        let text = leg.branch_test(
            "const FALSIFY = fileURLToPath(new URL(\"falsify.ts\", import.meta.url));\n",
        )?;
        let result = leg.change_script(
            "scripts/falsify.ts",
            (path, &text),
            &[("STUB_STATUS", "passed")],
        )?;
        Ok((
            result.status,
            result
                .output
                .contains("SURVIVED scripts/falsify.medium.test.ts › caps"),
            leg.log().contains("SOURCE: export const s = 1;"),
        ))
    })
}

// on a branch that changes the Makefile

/// A new test that names the Makefile.
fn makefile_test(leg: &Leg) -> Result<(&'static str, String)> {
    Ok((
        "scripts/m.test.ts",
        leg.branch_test("const MAKEFILE = join(repo, \"Makefile\");\n")?,
    ))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_a_new_test_that_names_the_makefile_against_the_base_s_makefile() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true, true), |leg| {
        let (path, text) = makefile_test(leg)?;
        let result = leg.change_script("Makefile", (path, &text), &[])?;
        Ok((
            result.status,
            result.output.contains("KILLED   scripts/m.test.ts › caps"),
            leg.log().contains("SOURCE: export const s = 1;"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_when_a_test_that_names_the_makefile_passes_without_the_change_rather_than_asking_a_control()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true), |leg| {
        let (path, text) = makefile_test(leg)?;
        let result = leg.change_script("Makefile", (path, &text), &[("STUB_STATUS", "passed")])?;
        Ok((
            result.status,
            result.output.contains("SURVIVED scripts/m.test.ts › caps"),
        ))
    })
}

// on a branch that changes the standards corpus

const CORPUS_RUNNER: &str = "scripts/standards-corpus.test.ts";
const CORPUS: &str = "standards/corpus/x.toml";
const W_TEST: &str = "it(\"w\", () => [\"w.rs\"]);";

fn moved_case() -> String {
    format!(
        "[[case]]\nname = \"w as data\"\nfrom = \"{TEST} › w\"\nfiles = {{ \"w.rs\" = \"\" }}\n"
    )
}

/// The branch moves `w` out of its test file into the corpus, changing no source.
fn moves_w() -> Vec<(&'static str, String)> {
    vec![
        (TEST, lines(&[IMPORTS, "it(\"v\", () => {});"])),
        (CORPUS, moved_case()),
    ]
}

impl Leg {
    /// Remakes the branch on a base with a corpus runner that runs scripts/x.ts and a test file
    /// holding `v` and `w`, and `base_also`; then commits `head`'s files on it, removing `gone`,
    /// and runs falsify with the stub reporting the runner's case `title`.
    fn corpus_branch(
        &mut self,
        head: &[(&str, String)],
        title: &str,
        extra: &[(&str, &str)],
        gone: &[&str],
        base_also: &[(&str, &str)],
    ) -> Result<Outcome> {
        let at = self.fx.base.clone();
        self.git(&["reset", "--quiet", "--hard", &at])?;
        let mut base: Vec<(&str, String)> = vec![
            (SCRIPT, "export const s = 1;\n".to_owned()),
            (
                CORPUS_RUNNER,
                "import { s } from \"./x.ts\";\nfor (const c of cases) it(c.name, () => {});\n"
                    .to_owned(),
            ),
            (TEST, lines(&[IMPORTS, "it(\"v\", () => {});", W_TEST])),
        ];
        base.extend(base_also.iter().map(|(p, t)| (*p, (*t).to_owned())));
        for (path, text) in &base {
            self.write(path, text)?;
        }
        let mut add = vec!["add"];
        add.extend(base.iter().map(|(p, _)| *p));
        self.git(&add)?;
        self.git(&["commit", "--quiet", "-m", "test: base"])?;
        let at = self.head("HEAD")?;
        for (path, text) in head {
            self.write(path, text)?;
        }
        let mut add = vec!["add"];
        add.extend(head.iter().map(|(p, _)| *p));
        self.git(&add)?;
        if !gone.is_empty() {
            let mut rm = vec!["rm", "--quiet"];
            rm.extend(gone);
            self.git(&rm)?;
        }
        self.git(&["commit", "--quiet", "-m", "test: corpus"])?;
        let stub = [("STUB_TEST", CORPUS_RUNNER), ("STUB_TITLE", title)];
        self.falsify(&["--base", &at], &[&stub[..], extra].concat())
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_a_new_case_by_its_name_against_the_base_s_source() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true, true), |leg| {
        let result = leg.corpus_branch(
            &[
                (SCRIPT, "export const s = 2;\n".to_owned()),
                (CORPUS, "[[case]]\nname = \"new rule\"\n".to_owned()),
            ],
            "new rule",
            &[("STUB_SOURCE", SCRIPT)],
            &[],
            &[],
        )?;
        Ok((
            result.status,
            result
                .output
                .contains(&format!("KILLED   {CORPUS_RUNNER} › new rule")),
            leg.log().contains("SOURCE: export const s = 1;"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_the_runner_s_tests_as_the_corpus_s_cases_never_as_the_calls_in_its_source() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true, false), |leg| {
        let result = leg.corpus_branch(
            &[
                (SCRIPT, "export const s = 2;\n".to_owned()),
                (
                    CORPUS_RUNNER,
                    "import { s } from \"./x.ts\";\nit.each(cases)(\"%s\", () => {});\n".to_owned(),
                ),
                (CORPUS, "[[case]]\nname = \"new rule\"\n".to_owned()),
            ],
            "new rule",
            &[("STUB_SOURCE", SCRIPT)],
            &[],
            &[],
        )?;
        Ok((
            result.status,
            result
                .output
                .contains(&format!("KILLED   {CORPUS_RUNNER} › new rule")),
            result.output.contains(&format!("{CORPUS_RUNNER} › %s")),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_a_case_moved_out_of_a_removed_test_at_the_base_though_no_source_changed() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(0), true, true), |leg| {
        let result = leg.corpus_branch(
            &moves_w(),
            "w as data",
            &[("STUB_STATUS", "passed")],
            &[],
            &[],
        )?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "MOVED    {CORPUS_RUNNER} › w as data (from {TEST} › w; the base passes it)"
            )),
            leg.log().contains(&format!(
                "VITEST: exec vitest run --project unit {CORPUS_RUNNER}"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_a_moved_case_the_base_s_check_doesn_t_pass_as_one_whose_finding_was_altered() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true), |leg| {
        let result = leg.corpus_branch(
            &moves_w(),
            "w as data",
            &[
                ("STUB_STATUS", "failed"),
                (
                    "STUB_FAILURE",
                    "AssertionError: expected [ 'a.rs:2: no' ] to deeply equal [ 'a.rs:1: no' ]",
                ),
            ],
            &[],
            &[],
        )?;
        Ok((
            result.status,
            in_order(
                &result.output,
                &[
                    "moved cases don't match their old tests at the base",
                    &format!("w as data (from {TEST} › w)\n"),
                    "failed: AssertionError: expected [ 'a.rs:2: no' ]",
                ],
            ),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_a_moved_case_the_base_never_reports_as_one_that_didn_t_pass_there() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true), |leg| {
        let result = leg.corpus_branch(
            &moves_w(),
            "not the case",
            &[("STUB_STATUS", "passed")],
            &[],
            &[],
        )?;
        Ok((
            result.status,
            in_order(
                &result.output,
                &[
                    "moved cases don't match their old tests at the base",
                    &format!("w as data (from {TEST} › w)"),
                ],
            ),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_a_case_whose_from_names_a_test_the_branch_kept_and_says_why_it_isn_t_moved() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, true), |leg| {
        let keeps_w: Vec<(&str, String)> = moves_w()
            .into_iter()
            .map(|(path, text)| {
                let text = if path == CORPUS {
                    text.replace("› w", "› v")
                } else {
                    text
                };
                (path, text)
            })
            .collect();
        let result = leg.corpus_branch(
            &keeps_w,
            "w as data",
            &[("STUB_STATUS", "passed")],
            &[],
            &[],
        )?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "the case w as data isn't moved from {TEST} › v (HEAD still has a test \"v\" in \
                 {TEST}), so it is judged"
            )),
            result
                .output
                .contains(&format!("INVALID  {CORPUS_RUNNER} › w as data")),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn with_nothing_to_revert_runs_only_the_moved_cases_never_another_new_test() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, false, true), |leg| {
        let other = "packages/a/src/y.test.ts";
        let mut head = moves_w();
        head.push((other, lines(&[IMPORTS, "it(\"caps\", () => {});"])));
        let result = leg.corpus_branch(
            &head,
            "w as data",
            &[("STUB_STATUS", "passed"), ("STUB_EACH", "1")],
            &[],
            &[],
        )?;
        let log = leg.log();
        Ok((
            result.status,
            result.output.contains(&format!("INVALID  {other} › caps")),
            log.contains(other),
            log.contains(&format!(
                "VITEST: exec vitest run --project unit {CORPUS_RUNNER}"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_branch_whose_corpus_head_can_t_read_so_no_stray_file_freezes_its_cases() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true), |leg| {
        let result = leg.corpus_branch(
            &[(CORPUS, "[[case]\n".to_owned())],
            "w as data",
            &[("STUB_STATUS", "passed")],
            &[],
            &[],
        )?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "HEAD's standards/corpus/ can't be read ({CORPUS}:"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn counts_head_s_cases_as_one_test_whose_title_couldn_t_be_read_when_the_base_s_corpus_can_t_be_read()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, true), |leg| {
        let result = leg.corpus_branch(
            &[(CORPUS, "[[case]]\nname = \"x\"\n".to_owned())],
            "x",
            &[("STUB_STATUS", "passed")],
            &[],
            &[(CORPUS, "[[case]\n")],
        )?;
        Ok((
            result.status,
            result.output.contains("the base's corpus can't be read"),
            result.output.contains(&format!(
                "INVALID  {CORPUS_RUNNER} › <unparsed test in {CORPUS_RUNNER}>"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_every_file_under_the_corpus_so_one_that_isn_t_a_case_file_can_t_slip_by() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true), |leg| {
        let nested = "standards/corpus/rules/decoders.toml";
        let result = leg.corpus_branch(
            &[(nested, "[rules]\n".to_owned())],
            "w as data",
            &[("STUB_STATUS", "passed")],
            &[],
            &[],
        )?;
        Ok((
            result.status,
            result
                .output
                .contains(&format!("can't be read ({nested} isn't a case file")),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_change_to_the_corpus_on_a_branch_with_no_runner_to_run_its_cases() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true), |leg| {
        let result = leg.corpus_branch(
            &[(CORPUS, "[[case]]\nname = \"x\"\n".to_owned())],
            "x",
            &[],
            &[CORPUS_RUNNER],
            &[],
        )?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "standards/corpus/ changed, but HEAD has no {CORPUS_RUNNER} to run its cases"
            )),
        ))
    })
}

// on a branch with new tests in two vitest projects

const API: &str = "tests/api/y.test.ts";

impl Leg {
    /// Commits a new test of packages/a in each of `files`, under tests/api.
    fn api_tests(&self, files: &[&str]) -> Result<()> {
        let text = self.branch_test("import { v } from \"../../packages/a/src/x.ts\";\n")?;
        for file in files {
            self.write(file, &text)?;
        }
        let mut add = vec!["add"];
        add.extend(files);
        self.git(&add)?;
        self.git(&["commit", "--quiet", "-m", "test: api"])
            .map(drop)
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_without_a_verdict_when_vitest_can_t_name_the_tests_projects() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    alike(&(Some(1), true, false, false), |leg| {
        let result = leg.against_base(&[("STUB_FAIL_LIST", "1")])?;
        let out = &result.output;
        Ok((
            result.status,
            out.contains(
                "couldn't name the projects of the tests to judge (it exited with code 1), so \
                 none can be judged. The end of what it printed:\n  Error: stub config failed to \
                 load\n",
            ),
            ["KILLED", "SURVIVED", "INVALID"]
                .iter()
                .any(|v| out.contains(v)),
            leg.log().contains("VITEST:"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_each_project_s_targets_in_a_run_of_its_own_and_judges_them_all() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = (
        Some(0),
        vec![
            format!("VITEST: exec vitest run --project unit {TEST}"),
            format!("VITEST: exec vitest run --project api {API}"),
        ],
        vec![TEST, API],
    );
    alike(&expected, |leg| {
        leg.api_tests(&[API])?;
        let result = leg.against_base(&[("STUB_EACH", "1")])?;
        Ok((
            result.status,
            vitest_runs(&leg.log()),
            [TEST, API]
                .into_iter()
                .filter(|f| result.output.contains(&format!("KILLED   {f} › caps")))
                .collect::<Vec<_>>(),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn doesn_t_run_the_soak_project_whose_runs_outlast_its_cap_and_asks_a_control_of_its_tests()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    // The project, not the path, is what falsify keys on.
    let soak = "tests/api/z.soak.test.ts";
    let why = "the soak project, which falsify doesn't run: its runs outlast falsify's cap";
    let expected = (
        Some(1),
        vec![
            format!("VITEST: exec vitest run --project unit {TEST}"),
            format!("VITEST: exec vitest run --project api {API}"),
        ],
        true,
        true,
        true,
        true,
    );
    alike(&expected, |leg| {
        leg.api_tests(&[API, soak])?;
        let result = leg.against_base(&[("STUB_EACH", "1")])?;
        let out = &result.output;
        Ok((
            result.status,
            vitest_runs(&leg.log()),
            out.contains(&format!(
                "falsify: not running the soak project (1 file): {why}\n"
            )),
            out.contains(&format!("INVALID  {soak} › caps (no report from {why})")),
            out.contains(&format!("KILLED   {API} › caps")),
            out.contains(&format!(
                "Control: {soak} › caps: <what you broke> -> <how it failed>"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_as_it_goes_which_project_s_run_it_starts_and_how_long_each_took() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected: Vec<String> = Vec::from([
        "falsify: running the unit project (1 file)",
        "falsify: the unit run took N s",
        "falsify: running the api project (1 file)",
        "falsify: the api run took N s",
    ])
    .into_iter()
    .map(str::to_owned)
    .collect();
    alike(&expected, |leg| {
        leg.api_tests(&[API])?;
        let result = leg.against_base(&[("STUB_EACH", "1")])?;
        Ok(result
            .output
            .lines()
            .filter(|l| l.starts_with("falsify: running ") || l.starts_with("falsify: the "))
            .map(
                |l| match l.strip_suffix(" s").and_then(|t| t.rsplit_once(' ')) {
                    Some((head, n)) if n.chars().all(|c| c.is_ascii_digit()) => {
                        format!("{head} N s")
                    }
                    _ => l.to_owned(),
                },
            )
            .collect::<Vec<_>>())
    })
}

// stopped on a signal

/// What a run said of two Ctrl-Cs while its vitest run hangs: whether the stub got a SIGTERM,
/// whether the run was still stopping at the second, its exit, whether the stub stopped, and what
/// was left behind.
type CtrlCs = (bool, bool, Option<i32>, bool, Vec<String>);

fn ended(termed: bool) -> CtrlCs {
    (termed, true, Some(130), true, Vec::new())
}

/// Starts the leg's falsify with `extra`, hangs its vitest run, and sends it two Ctrl-Cs.
fn ctrl_c_twice(leg: &mut Leg, extra: &[(&str, &str)]) -> Result<CtrlCs> {
    let hang = [("STUB_HANG_VITEST", "1"), ("STUB_STUBBORN", "1")];
    let mut child = leg.fx.start_half(leg.half, &[&hang[..], extra].concat())?;
    let stub = leg
        .fx
        .logged_pid("HANGING", Duration::from_secs(60))
        .ok_or("no run hung")?;
    signal(child.id(), Signal::INT)?;
    let termed = (0..50).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        leg.fx.stub_log().contains("TERMED")
    });
    // Still stopping, so the second Ctrl-C lands while it does.
    let waiting = !child.has_ended()?;
    signal(child.id(), Signal::INT)?;
    let status = child.wait()?;
    Ok((
        termed,
        waiting,
        status,
        stops_within(stub, Duration::from_secs(5)),
        leftovers_of(leg)?,
    ))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn on_a_second_ctrl_c_while_it_stops_the_typescript_run_still_stops_it_and_removes_its_worktree()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    // node's falsify ends its run on a Ctrl-C, so the stub sees a SIGTERM; the rail signals
    // nothing, and stops once the run it is waiting on ends.
    each(
        &[(Half::Node, &ended(true)), (Half::Rail, &ended(false))],
        |leg| ctrl_c_twice(leg, &[]),
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn hands_the_run_to_node_when_told_to_so_a_ctrl_c_ends_it_as_node_s_falsify_does() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    // Only node's falsify sends the stub a SIGTERM, so a rail that judged the run itself fails.
    let mut leg = Leg {
        fx: Fx::new()?,
        half: Half::Rail,
        said: Vec::new(),
    };
    let seen = ctrl_c_twice(&mut leg, &[("BZ_FALSIFY_VITEST_HALF", "node")])?;
    assert_eq!(seen, ended(true), "{}", leg.said.join("--- again\n"));
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_checks_nothing_on_a_branch_with_no_ported_trailer_and_makes_no_worktree() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(0), true, true), |leg| {
        leg.ported_branch()?;
        let ran = leg.port_cover()?;
        Ok((
            ran.status,
            ran.output
                .contains("port-cover: no Ported: trailer on the branch, so nothing to check.\n"),
            leg.fx.falsify_worktrees()?.is_empty(),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_fails_a_ported_trailer_that_doesn_t_apply_naming_it_and_why() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, true), |leg| {
        leg.ported_branch_of(&["tests/holder/gone.test.ts"], &["tests::holds"])?;
        leg.trailer("Ported: tests/holder/gone.test.ts › missing -> bazhen-holder › tests::holds")?;
        let ran = leg.port_cover()?;
        Ok((
            ran.status,
            ran.output.contains(
                "port-cover: refused: Ported: tests/holder/gone.test.ts › missing -> bazhen-holder \
                 › tests::holds doesn't apply (the base has no test \"missing\" in \
                 tests/holder/gone.test.ts), so the port it claims is unchecked.",
            ),
            leg.fx.falsify_worktrees()?.is_empty(),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_refuses_an_api_port_until_api_ports_are_supported_and_a_port_to_another_crate()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, true, true), |leg| {
        leg.ported_branch_of(
            &["tests/api/gone.test.ts", "tests/holder/gone.test.ts"],
            &["tests::reads_a_frame", "tests::holds"],
        )?;
        leg.fx.commit(&[
            "--allow-empty",
            "-m",
            "test: port",
            "-m",
            "Ported: tests/api/gone.test.ts › gone -> bazhen-holder › tests::reads_a_frame\n\
             Ported: tests/holder/gone.test.ts › gone -> bazhen › tests::holds",
        ])?;
        let ran = leg.port_cover()?;
        Ok((
            ran.status,
            ran.output.contains(
                "port-cover: refused: Ported: tests/api/gone.test.ts › gone -> bazhen-holder › \
                 tests::reads_a_frame doesn't apply (tests/api/gone.test.ts is an api test, and \
                 port-cover doesn't check api ports until they are supported",
            ),
            ran.output.contains(
                "port-cover: refused: Ported: tests/holder/gone.test.ts › gone -> bazhen › \
                 tests::holds doesn't apply (bazhen › tests::holds is in bazhen, and a port of a \
                 holder test goes to bazhen-holder",
            ),
            leg.fx.falsify_worktrees()?.is_empty(),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_holds_a_port_whose_rust_test_fails_on_its_own_assertion_where_the_typescript_one_did()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(0), true), |leg| {
        leg.cover_branch(GONE, PORTED_TO, &[&zero_kills_at(PORTED_ASSERTION)])?;
        let ran = leg.port_cover_with(&[("STUB_FAIL_IF", "MUTATED")])?;
        Ok((
            ran.status,
            ran.output.contains(&format!(
                "port-cover: COVERED {PAIR}: it fails under each of the 1 mutant(s) the \
                 TypeScript test failed under, of 1 on that test's lines\n"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_fails_a_port_whose_rust_test_passes_under_a_mutant_the_typescript_one_failed_under()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true), |leg| {
        leg.cover_branch(GONE, PORTED_TO, &[])?;
        let ran = leg.port_cover_with(&[("STUB_FAIL_IF", "MUTATED")])?;
        Ok((
            ran.status,
            ran.output.contains(&format!(
                "port-cover: MISSED {PAIR}: the TypeScript test failed under {LIB}:{B_LINE}:5: {ZERO}, \
                 and the Rust test didn't fail on an assertion of its own\n"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_doesn_t_count_a_rust_test_that_fails_under_a_mutant_in_product_code_not_its_own()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true), |leg| {
        leg.cover_branch(GONE, PORTED_TO, &[&zero_kills_at(IN_PRODUCT)])?;
        let ran = leg.port_cover_with(&[("STUB_FAIL_IF", "MUTATED")])?;
        Ok((
            ran.status,
            ran.output.contains(&format!(
                "port-cover: MISSED {PAIR}: the TypeScript test failed under {LIB}:{B_LINE}:5: {ZERO}, \
                 and the Rust test didn't fail on an assertion of its own\n"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_leaves_a_port_whose_typescript_test_fails_under_no_mutant_unchecked_until_a_control()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, Some(0), true), |leg| {
        leg.cover_branch(GONE, PORTED_TO, &[&zero_kills_at(PORTED_ASSERTION)])?;
        let unchecked = leg.port_cover_with(&[])?;
        leg.trailer(&format!(
            "Control: {PORTED_TO}: return 0 from b -> assertion failed"
        ))?;
        let controlled = leg.port_cover_with(&[])?;
        Ok((
            unchecked.status,
            unchecked.output.contains(&format!(
                "port-cover: UNCHECKED {PAIR}: the TypeScript test failed under none of the 1 \
                 mutant(s) on its lines, so add a Control: trailer for {PORTED_TO}, showing it \
                 fails on a hand-made break\n"
            )),
            controlled.status,
            controlled.output.contains(&format!(
                "port-cover: COVERED {PAIR}: the TypeScript test failed under none of the 1 \
                 mutant(s) on its lines, and a Control: trailer shows the Rust test can fail\n"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_refuses_a_port_to_a_rust_test_head_doesn_t_have_before_it_builds_anything()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, false), |leg| {
        leg.cover_branch(GONE, "tests::missing", &[])?;
        let ran = leg.port_cover_with(&[])?;
        Ok((
            ran.status,
            ran.output.contains(
                "port-cover: refused: bazhen-holder › tests::missing isn't a Rust test at HEAD.\n",
            ),
            leg.log().contains("BUILD: "),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_refuses_a_branch_that_changes_a_source_the_ported_binary_is_built_from() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, false), |leg| {
        leg.cover_branch(GONE, PORTED_TO, &[])?;
        leg.write(LIB, &format!("{}// changed\n", lib_after()))?;
        leg.git(&["add", LIB])?;
        leg.fx.commit(&["-m", "fix: b"])?;
        let ran = leg.port_cover_with(&[])?;
        Ok((
            ran.status,
            ran.output.contains(&format!(
                "port-cover: refused: the branch changes {LIB}, which a ported test's binary is \
                 built from, so the base and HEAD don't build the same code: a port changes \
                 tests only.\n"
            )),
            leg.log().contains("BUILD: "),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_refuses_a_pair_whose_typescript_or_rust_test_fails_with_no_mutant_and_tries_none()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, 1, Some(1), true, false), |leg| {
        // The Rust test fails on its own assertion whatever b holds.
        leg.cover_branch(
            GONE,
            PORTED_TO,
            &[&format!("fn b|{PORTED_TO}|{PORTED_ASSERTION}")],
        )?;
        let ts_fails = leg.port_cover_with(&[("STUB_STATUS", "failed")])?;
        let ts_runs = leg.log().matches("VITEST: ").count();
        let rust_fails = leg.port_cover_with(&[])?;
        Ok((
            ts_fails.status,
            ts_fails.output.contains(
                "port-cover: refused: tests/holder/gone.test.ts › gone didn't pass against the \
                 coverage build at the base (failed), so the lines it runs are unknown.\n",
            ),
            ts_runs,
            rust_fails.status,
            rust_fails.output.contains(&format!(
                "port-cover: refused: the Rust test {HOLDER} › {PORTED_TO} fails with no mutant \
                 applied.\n"
            )),
            leg.log().contains("MUTANTS: "),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_misses_a_port_whose_rust_test_can_t_say_under_a_mutant_the_typescript_one_failed_under()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, true), |leg| {
        leg.cover_branch(GONE, PORTED_TO, &[&zero_kills_at(PORTED_ASSERTION)])?;
        // The Rust run hangs under the mutant, past its limit, where the TypeScript test fails.
        let ran = leg.port_cover_with(&[
            ("STUB_FAIL_IF", "MUTATED"),
            ("STUB_HANG", "1"),
            ("FALSIFY_RUST_TIMEOUT_MS", "2000"),
        ])?;
        Ok((
            ran.status,
            ran.output.contains(&format!(
                "port-cover: MISSED {PAIR}: the TypeScript test failed under {LIB}:{B_LINE}:5: {ZERO}, \
                 and the Rust test didn't fail on an assertion of its own\n"
            )),
            ran.output.contains(
                "port-cover: the Rust run was ended at its time limit, so it can't say what \
                 failed, and no Rust test counts as failing under this mutant.\n",
            ),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_refuses_a_pair_whose_typescript_test_left_no_coverage_profile() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, false), |leg| {
        leg.cover_branch_running(GONE, PORTED_TO, &[&zero_kills_at(PORTED_ASSERTION)], None)?;
        let ran = leg.port_cover_with(&[("STUB_FAIL_IF", "MUTATED")])?;
        Ok((
            ran.status,
            ran.output.contains(
                "port-cover: refused: tests/holder/gone.test.ts › gone left no coverage profile, \
                 so the lines it runs are unknown.\n",
            ),
            leg.log().contains("MUTANTS: "),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_refuses_a_pair_whose_typescript_test_ran_no_line_of_the_code() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, false), |leg| {
        leg.cover_branch_running(
            GONE,
            PORTED_TO,
            &[&zero_kills_at(PORTED_ASSERTION)],
            Some(""),
        )?;
        let ran = leg.port_cover_with(&[("STUB_FAIL_IF", "MUTATED")])?;
        Ok((
            ran.status,
            ran.output.contains(
                "port-cover: refused: tests/holder/gone.test.ts › gone ran no line of the code it \
                 ports, so there is nothing to mutate.\n",
            ),
            leg.log().contains("MUTANTS: "),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_refuses_a_pair_whose_unmutated_rust_run_ends_at_its_limit_naming_the_limit()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, false, false), |leg| {
        leg.cover_branch(GONE, PORTED_TO, &[&zero_kills_at(PORTED_ASSERTION)])?;
        let ran = leg.port_cover_with(&[
            ("STUB_HANG_UNMUTATED", "1"),
            ("FALSIFY_RUST_TIMEOUT_MS", "2000"),
        ])?;
        Ok((
            ran.status,
            ran.output.contains(
                "port-cover: refused: the Rust run with no mutant applied was ended at its time \
                 limit, so whether the ported tests pass is unknown.\n",
            ),
            ran.output.contains("fails with no mutant applied"),
            leg.log().contains("MUTANTS: "),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn port_cover_refuses_a_port_whose_coverage_run_ran_another_test_whose_name_ends_as_its_does()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    rail_only(&(Some(1), true, false), |leg| {
        let also = format!("{GONE}it(\"is gone\", () => {{}});\n");
        leg.cover_branch(&also, PORTED_TO, &[&zero_kills_at(PORTED_ASSERTION)])?;
        let ran = leg.port_cover_with(&[("STUB_ALSO_TITLE", "is gone")])?;
        Ok((
            ran.status,
            ran.output.contains(
                "port-cover: refused: 1 other tests ran with tests/holder/gone.test.ts › gone, \
                 whose names end as its does, so the lines it runs alone are unknown.\n",
            ),
            leg.log().contains("MUTANTS: "),
        ))
    })
}
