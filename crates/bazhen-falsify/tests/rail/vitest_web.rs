//! The vitest half's cases of a new web test, which needs no `Control:` line: reverting judges it,
//! or it only has to pass at HEAD.

use crate::fixture::{Outcome, Result};
use crate::vitest_guards::{MARK, break_of, marked};
use crate::vitest_half::{Leg, STRAYS, judged, leftovers_of};

const WEB_SOURCE: &str = "packages/web-ui/src/w.ts";
const WEB_TEST: &str = "packages/web-ui/src/w.test.ts";
const S2: &str = "export const s = 2;";
const IMPORTING: &str = "import { s } from \"./w.ts\";\nit(\"caps\", () => {});\n";
const IMPORTING_NOTHING: &str = "it(\"caps\", () => {});\n";
const PASSES: (&str, &str) = ("STUB_STATUS", "passed");
/// The new test fails as it loads at the base, whose source lacks what it imports.
const LOADS_ONLY_AT_HEAD: (&str, &str) = ("STUB_LOAD_IF", "s = 1");
const FAILS_WHEN_MARKED: (&str, &str) = ("STUB_FAIL_IF", MARK);

/// What falsify made of the web test `caps`.
#[derive(Debug, PartialEq)]
struct Seen {
    status: Option<i32>,
    line: String,
    asks_control: bool,
    leftovers: Vec<String>,
}

fn seen(status: i32, line: &str) -> Seen {
    Seen {
        status: Some(status),
        line: line.to_owned(),
        asks_control: false,
        leftovers: Vec::new(),
    }
}

fn of(leg: &Leg, outcome: &Outcome) -> Result<Seen> {
    let caps = format!(" {WEB_TEST} › caps");
    Ok(Seen {
        status: outcome.status,
        line: (outcome.output.lines())
            .find(|l| l.contains(&caps))
            .unwrap_or_default()
            .trim()
            .to_owned(),
        asks_control: outcome.output.contains("<what you broke>"),
        leftovers: leftovers_of(leg)?,
    })
}

/// Falsify again, against the base `change_script` gave the web test.
fn again(leg: &mut Leg, base: &str, extra: &[(&str, &str)]) -> Result<Outcome> {
    let stub = [("STUB_SOURCE", WEB_SOURCE), ("STUB_TEST", WEB_TEST)];
    leg.falsify(&["--base", base], &[&stub[..], extra].concat())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn passes_a_web_test_the_base_can_t_load_once_it_passes_at_head() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = seen(0, &format!("UNJUDGED {WEB_TEST} › caps"));
    judged(&expected, |leg| {
        let stub = [PASSES, LOADS_ONLY_AT_HEAD];
        let ran = leg.change_script(WEB_SOURCE, (WEB_TEST, IMPORTING), &stub)?;
        of(leg, &ran)
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_of_a_web_test_that_passes_without_the_change_that_it_imports_none_of_it() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = seen(
        0,
        &format!(
            "UNJUDGED {WEB_TEST} › caps (passes without the change, and imports nothing it changed)"
        ),
    );
    judged(&expected, |leg| {
        let ran = leg.change_script(WEB_SOURCE, (WEB_TEST, IMPORTING_NOTHING), &[PASSES])?;
        of(leg, &ran)
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_a_web_test_that_fails_at_head_too_and_asks_no_control_of_it() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = seen(
        1,
        &format!("INVALID  {WEB_TEST} › caps (doesn't pass at HEAD: AssertionError: no)"),
    );
    judged(&expected, |leg| {
        let stub = [
            ("STUB_STATUS", "failed"),
            ("STUB_FAILURE", "AssertionError: no"),
            LOADS_ONLY_AT_HEAD,
        ];
        let ran = leg.change_script(WEB_SOURCE, (WEB_TEST, IMPORTING), &stub)?;
        of(leg, &ran)
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_a_new_web_test_at_head_when_the_branch_changes_no_source() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = (
        seen(
            0,
            &format!("UNJUDGED {WEB_TEST} › caps (the branch changes no source to revert)"),
        ),
        seen(
            1,
            &format!("INVALID  {WEB_TEST} › caps (doesn't pass at HEAD: AssertionError: no)"),
        ),
    );
    judged(&expected, |leg| {
        leg.write(WEB_SOURCE, &format!("{S2}\n"))?;
        leg.git(&["add", WEB_SOURCE])?;
        leg.git(&["commit", "--quiet", "-m", "feat: s2"])?;
        let base = leg.head("HEAD")?;
        leg.write(WEB_TEST, IMPORTING)?;
        leg.git(&["add", WEB_TEST])?;
        leg.git(&["commit", "--quiet", "-m", "test: caps"])?;
        let passing = again(leg, &base, &[PASSES])?;
        let passing = of(leg, &passing)?;
        let fails = [
            ("STUB_STATUS", "failed"),
            ("STUB_FAILURE", "AssertionError: no"),
        ];
        let failing = again(leg, &base, &fails)?;
        Ok((passing, of(leg, &failing)?))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ignores_a_web_test_s_control_lines_saying_so_and_running_none_of_their_breaks() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = (
        seen(0, &format!("UNJUDGED {WEB_TEST} › caps")),
        true,
        false,
        Vec::new(),
    );
    judged(&expected, |leg| {
        let stub = [PASSES, LOADS_ONLY_AT_HEAD, FAILS_WHEN_MARKED];
        leg.change_script(WEB_SOURCE, (WEB_TEST, IMPORTING), &stub)?;
        let base = leg.head("HEAD~1")?;
        let caps = format!("Control: {WEB_TEST} › caps: marks s");
        let gone = format!("Control: {WEB_TEST} › gone: marks s");
        let lines = [&caps, &gone].map(|line| format!("{line} -> failed"));
        leg.guard_commit(
            &[break_of(WEB_SOURCE, S2, &marked(S2))],
            &[&lines[0], &lines[1]],
            "verbatim",
        )?;
        let ran = again(leg, &base, &stub)?;
        Ok((
            of(leg, &ran)?,
            ran.output.contains(&format!("\n  {caps}\n  {gone}\n")),
            ran.output.contains(STRAYS),
            leg.sources_under_breaks(),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn still_fails_a_surviving_web_test_until_a_guard_s_break_fails_it() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = (
        seen(1, &format!("SURVIVED {WEB_TEST} › caps")),
        seen(0, &format!("GUARDED  {WEB_TEST} › caps")),
    );
    judged(&expected, |leg| {
        let stub = [PASSES, FAILS_WHEN_MARKED];
        let ran = leg.change_script(WEB_SOURCE, (WEB_TEST, IMPORTING), &stub)?;
        let survived = of(leg, &ran)?;
        let base = leg.head("HEAD~1")?;
        leg.guard_commit(
            &[break_of(WEB_SOURCE, S2, &marked(S2))],
            &[&format!("Guard: {WEB_TEST} › caps: marks s")],
            "verbatim",
        )?;
        let ran = again(leg, &base, &stub)?;
        Ok((survived, of(leg, &ran)?))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_a_web_test_whose_title_it_can_t_read_asking_a_literal_one() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true, false), |leg| {
        let test = "import { s } from \"./w.ts\";\nit(name, () => {});\n";
        let ran = leg.change_script(WEB_SOURCE, (WEB_TEST, test), &[PASSES])?;
        Ok((
            ran.status,
            (ran.output).contains(&format!("Give each test a literal title:\n  {WEB_TEST}")),
            ran.output.contains("UNJUDGED"),
        ))
    })
}
