//! The vitest half's cases of a `Guard:`, judged as `vitest_half`'s are: a branch that guards a
//! test of behaviour the base already has. Each case is a repository of its own, so a guard's
//! commit is named by its place among the case's guards, `<0>`, `<1>` and on, in what a case
//! compares. The case of a break that leaves a
//! file signalling isn't here: the rail runs only in the sandbox, where that check always passes.

use crate::fixture::{Result, SOURCE, TEST, lines};
use crate::vitest_binaries::CLI_SAID;
use crate::vitest_half::{Leg, STRAYS, judged, leftovers_of};

pub(crate) const MARK: &str = "BROKEN";
/// The most commits with a guard's break falsify runs.
const MAX_BREAKS: usize = 10;
pub(crate) const V2: &str = "export const v = 2;";
pub(crate) const IMPORTS: &str = "import { v } from \"./x.ts\";\n";
const MOVED: &str = "packages/a/src/y.test.ts";
/// The new test passes at the base and at HEAD, and fails while the source holds MARK.
const SURVIVES: [(&str, &str); 2] = [("STUB_STATUS", "passed"), ("STUB_FAIL_IF", MARK)];
/// The new test fails as it loads at the base, whose source lacks what it imports, passes at HEAD,
/// and fails while the source holds MARK.
pub(crate) const CONTROLLABLE: [(&str, &str); 3] = [
    ("STUB_STATUS", "passed"),
    ("STUB_FAIL_IF", MARK),
    ("STUB_LOAD_IF", "v = 1"),
];
const RESHAPES: &str = "must only modify text: it may not create, delete, rename or copy a file, \
                        change a mode, or be binary";

pub(crate) fn guard_line() -> String {
    format!("Guard: {TEST} › caps: marks v broken")
}

/// `line` with MARK in a string of its own, which changes its tokens.
pub(crate) fn marked(line: &str) -> String {
    format!("{line} \"{MARK}\";")
}

/// A ```` ```diff ```` block changing `from`, the first line of `file` at HEAD, to `to`.
pub(crate) fn break_of(file: &str, from: &str, to: &str) -> String {
    lines(&[
        "```diff",
        &format!("--- a/{file}"),
        &format!("+++ b/{file}"),
        "@@ -1 +1 @@",
        &format!("-{from}"),
        &format!("+{to}"),
        "```",
    ])
}

/// The break of `v` the stub fails `caps` under.
pub(crate) fn breaks_v() -> String {
    break_of(SOURCE, V2, &marked(V2))
}

/// The break of `v` to `V2` then `tail`.
pub(crate) fn breaks_v_to(tail: &str) -> String {
    break_of(SOURCE, V2, &format!("{V2} {tail}"))
}

pub(crate) fn test_in(name: &str) -> String {
    format!("packages/a/src/{name}.test.ts")
}

/// `text` with each of `commits` named by its place, `<0>` and on.
fn anon(text: &str, commits: &[String]) -> String {
    commits
        .iter()
        .enumerate()
        .fold(text.to_owned(), |t, (i, c)| {
            t.replace(c.as_str(), &format!("<{i}>"))
        })
}

/// What falsify printed beside a test `caps`, and its exit, and what the run left.
#[derive(Debug, PartialEq)]
pub(crate) struct Verdict {
    pub(crate) status: Option<i32>,
    pub(crate) line: String,
    pub(crate) leftovers: Vec<String>,
}

/// The verdict on `caps` when its guard doesn't hold, for the reason `why`.
fn unheld(why: &str) -> Verdict {
    Verdict {
        status: Some(1),
        line: format!("SURVIVED {TEST} › caps (its guard doesn't hold: {why})"),
        leftovers: Vec::new(),
    }
}

fn guarded_verdict() -> Verdict {
    Verdict {
        status: Some(0),
        line: format!("GUARDED  {TEST} › caps"),
        leftovers: Vec::new(),
    }
}

pub(crate) fn no_verdict() -> String {
    "it has no pass or fail under the break in <0> (a timeout, or no result)".to_owned()
}

pub(crate) fn not_its_own() -> String {
    "it fails under the break in <0>, but not on an assertion of its own".to_owned()
}

/// A refusal of a break of `file` for not being source the test imports that the branch changed.
fn not_imported(file: &str) -> impl Fn(&str) -> String {
    move |commit| {
        format!(
            "the break in {commit}: {file} isn't source the branch changed that the test imports"
        )
    }
}

pub(crate) fn test_support(file: &str) -> impl Fn(&str) -> String {
    move |commit| format!("the break in {commit}: {file} is test support")
}

pub(crate) fn test_file(file: &str) -> impl Fn(&str) -> String {
    move |commit| format!("the break in {commit}: {file} is a test file")
}

fn reshapes(commit: &str) -> String {
    format!("the break in {commit} {RESHAPES}")
}

/// A file's test `caps`, the break its guard or control gives, and why that break is refused.
pub(crate) type Refusal<'a> = (String, String, &'a dyn Fn(&str) -> String);

impl Leg {
    /// An empty commit on the branch whose message holds `blocks`, then the lines `guards`; its
    /// short name.
    pub(crate) fn guard_commit(
        &self,
        blocks: &[String],
        guards: &[&str],
        cleanup: &str,
    ) -> Result<String> {
        let cleanup = format!("--cleanup={cleanup}");
        let guards = guards.join("\n");
        let mut args = vec![
            "commit",
            "--quiet",
            "--allow-empty",
            &cleanup,
            "-m",
            "test: guard",
        ];
        for block in blocks {
            args.extend(["-m", block.as_str()]);
        }
        args.extend(["-m", &guards]);
        self.git(&args)?;
        Ok(self.head("HEAD")?.chars().take(12).collect())
    }

    /// A guard commit of `blocks` and the guard of `caps`.
    fn guarded(&self, blocks: &[String]) -> Result<String> {
        self.guard_commit(blocks, &[&guard_line()], "verbatim")
    }

    /// Amends the branch's commit with `files` added or changed.
    pub(crate) fn amend_branch(&self, files: &[(&str, &str)]) -> Result<()> {
        let mut add = vec!["add"];
        for (path, text) in files {
            self.write(path, text)?;
            add.push(path);
        }
        self.git(&add)?;
        self.git(&["commit", "--quiet", "--amend", "--no-edit"])
            .map(drop)
    }

    /// Runs falsify against the base, the test surviving but under MARK, then `extra`.
    pub(crate) fn surviving(&mut self, extra: &[(&str, &str)]) -> Result<crate::fixture::Outcome> {
        self.against_base(&[&SURVIVES[..], extra].concat())
    }

    /// What falsify printed beside `test`'s `caps`, each of `commits` by its place.
    pub(crate) fn guard_verdict(
        &mut self,
        extra: &[(&str, &str)],
        commits: &[String],
    ) -> Result<Verdict> {
        let result = self.surviving(extra)?;
        let line = result
            .output
            .lines()
            .find(|l| l.contains(&format!(" {TEST} › caps")))
            .unwrap_or_default()
            .trim();
        Ok(Verdict {
            status: result.status,
            line: anon(line, commits),
            leftovers: leftovers_of(self)?,
        })
    }

    /// Falsify's verdict on `caps` under one guard's marker break.
    fn under_one_break(&mut self, extra: &[(&str, &str)]) -> Result<Verdict> {
        let commit = self.guarded(&[breaks_v()])?;
        self.guard_verdict(extra, &[commit])
    }

    /// The source each vitest run under a guard's or a control's break saw, in order.
    pub(crate) fn sources_under_breaks(&self) -> Vec<Option<String>> {
        self.logged_under_breaks("SOURCE: ")
    }

    /// What follows `prefix` on the first line starting so that each vitest run under a guard's or
    /// a control's break logged, in order.
    pub(crate) fn logged_under_breaks(&self, prefix: &str) -> Vec<Option<String>> {
        let log = self.log();
        log.split("\nARGS: ")
            .filter(|run| {
                let first = run.lines().next().unwrap_or_default();
                first
                    .split("falsify-report-guard-")
                    .nth(1)
                    .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
            })
            .map(|run| {
                run.lines()
                    .find_map(|l| l.strip_prefix(prefix))
                    .map(str::to_owned)
            })
            .collect()
    }

    /// One falsify run over a test `caps` in each file `breaks` names, each guarded by a commit of
    /// its own holding that file's break. A file the branch lacks is written as `head` and `caps`.
    /// Its exit, and by file the line falsify printed beside its `caps`, with each guard's commit
    /// by its place.
    fn refused_each(
        &mut self,
        head: &str,
        breaks: &[Refusal<'_>],
    ) -> Result<(Option<i32>, Vec<String>)> {
        let guard = |file: &str| format!("Guard: {file} › caps: marks it broken");
        self.refused_each_by(head, breaks, &guard, &[])
    }

    /// `refused_each`, each commit holding the line `line` gives a file, and the stub `extra`
    /// beside the test surviving but under MARK.
    pub(crate) fn refused_each_by(
        &mut self,
        head: &str,
        breaks: &[Refusal<'_>],
        line: &dyn Fn(&str) -> String,
        extra: &[(&str, &str)],
    ) -> Result<(Option<i32>, Vec<String>)> {
        let caps = format!("{head}it(\"caps\", () => {{}});\n");
        let missing: Vec<(&str, &str)> = breaks
            .iter()
            .map(|(file, _, _)| file.as_str())
            .filter(|file| !self.fx.linked.join(file).exists())
            .map(|file| (file, caps.as_str()))
            .collect();
        self.amend_branch(&missing)?;
        let mut commits = Vec::new();
        for (file, block, _) in breaks {
            let line = line(file);
            commits.push(self.guard_commit(std::slice::from_ref(block), &[&line], "verbatim")?);
        }
        let result = self.surviving(&[&[("STUB_EACH", "1")][..], extra].concat())?;
        let printed = breaks
            .iter()
            .map(|(file, _, _)| {
                let line = result
                    .output
                    .lines()
                    .find(|l| l.contains(&format!(" {file} › caps")))
                    .unwrap_or_default();
                anon(line.trim(), &commits)
            })
            .collect();
        Ok((result.status, printed))
    }
}

/// What `refused_each` should print for `breaks`, the guard of the n-th by `<n>`.
fn refused_lines(breaks: &[Refusal<'_>]) -> Vec<String> {
    breaks
        .iter()
        .enumerate()
        .map(|(i, (file, _, why))| {
            format!(
                "SURVIVED {file} › caps (its guard doesn't hold: {})",
                why(&format!("<{i}>"))
            )
        })
        .collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_a_surviving_test_its_guard_s_break_fails_on_an_assertion_of_its_own() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(0), true, true, Vec::<String>::new()), |leg| {
        let commit = leg.guarded(&[breaks_v()])?;
        let result = leg.surviving(&[])?;
        Ok((
            result.status,
            result.output.contains(&format!("GUARDED  {TEST} › caps\n")),
            result.output.contains(&format!(
                "under the break in {commit}: AssertionError: expected 2 to be 3"
            )),
            leftovers_of(leg)?,
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn applies_a_break_whose_last_blank_context_line_git_s_message_cleanup_emptied() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(true, guarded_verdict()), |leg| {
        leg.amend_branch(&[(SOURCE, &format!("{V2}\n\nexport const w = 1;\n"))])?;
        let block = lines(&[
            "```diff",
            &format!("--- a/{SOURCE}"),
            &format!("+++ b/{SOURCE}"),
            "@@ -1,2 +1,2 @@",
            &format!("-{V2}"),
            &format!("+{}", marked(V2)),
            " ",
            "```",
        ]);
        leg.guard_commit(&[block], &[&guard_line()], "default")?;
        let message = leg.git(&["log", "-1", "--format=%B"])?;
        Ok((
            message.contains(&format!("+{}\n\n```", marked(V2))),
            leg.guard_verdict(&[], &[])?,
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_guarded_test_survived_when_it_passes_under_the_break() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&unheld("it passes under the break in <0>"), |leg| {
        leg.under_one_break(&[("STUB_FAIL_IF", "NOT THERE")])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_guarded_test_survived_when_it_times_out_under_the_break() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fail = format!("Error: Test timed out in 30000ms.\\n    at {TEST}:3:5");
    judged(&unheld(&no_verdict()), |leg| {
        leg.under_one_break(&[("STUB_FAIL_AS", &fail)])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_guarded_test_survived_when_it_fails_on_a_type_error_at_its_own_frame() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fail = format!("TypeError: v is undefined\\n    at {TEST}:3:5");
    judged(&unheld(&not_its_own()), |leg| {
        leg.under_one_break(&[("STUB_FAIL_AS", &fail)])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_guarded_test_survived_when_it_fails_on_an_assertion_in_a_helper() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fail = format!(
        "AssertionError: expected 2 to be 3\\n    at packages/a/src/helper.ts:1:1\\n    at \
         {TEST}:3:5"
    );
    judged(&unheld(&not_its_own()), |leg| {
        leg.under_one_break(&[("STUB_FAIL_AS", &fail)])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_guarded_test_survived_when_its_file_throws_as_it_loads() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&unheld(&no_verdict()), |leg| {
        leg.under_one_break(&[("STUB_FAIL_LOAD", "1")])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_guarded_test_survived_when_it_times_out_after_a_soft_assertion_fails() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fail = format!(
        "AssertionError: expected 2 to be 3\\n    at {TEST}:3:5\",\"Error: Test timed out in 30000ms."
    );
    judged(&unheld(&no_verdict()), |leg| {
        leg.under_one_break(&[("STUB_FAIL_AS", &fail)])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_guarded_test_survived_when_it_fails_at_head_without_the_break() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(
        &unheld("it doesn't pass at HEAD without a break, so a break failing it shows nothing"),
        |leg| leg.under_one_break(&[("STUB_FAIL_IF", V2)]),
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_survived_a_test_a_guard_names_in_a_commit_with_no_break() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&unheld("commit <0> holds no ```diff block"), |leg| {
        let commit = leg.guarded(&[])?;
        leg.guard_verdict(&[], &[commit])
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_before_it_applies_anything_a_break_the_test_feeds_itself_through_or_never_loads()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fixture = "packages/a/src/store/fixture.ts";
    let support = "packages/a/src/testing/fake.ts";
    let unloaded = "packages/a/src/other.ts";
    let own = test_in("own");
    let (as_fixture, as_support) = (test_support(fixture), test_support(support));
    let as_unloaded = not_imported(unloaded);
    let (as_own, as_test) = (test_file(&own), test_file(TEST));
    let imports = IMPORTS.trim_end();
    let breaks: [Refusal<'_>; 5] = [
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
            test_in("fake"),
            break_of(
                support,
                "export const g = 2;",
                &marked("export const g = 2;"),
            ),
            &as_support,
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
        (
            own.clone(),
            break_of(&own, imports, &marked(imports)),
            &as_own,
        ),
        (
            TEST.to_owned(),
            break_of(TEST, imports, &marked(imports)),
            &as_test,
        ),
    ];
    let head = format!(
        "{IMPORTS}import {{ f }} from \"./store/fixture.ts\";\nimport {{ g }} from \
         \"./testing/fake.ts\";\n"
    );
    judged(&(refused_lines(&breaks), Vec::new()), |leg| {
        leg.amend_branch(&[
            (fixture, "export const f = 2;\n"),
            (support, "export const g = 2;\n"),
            (unloaded, "export const h = 2;\n"),
        ])?;
        let (_, printed) = leg.refused_each(&head, &breaks)?;
        Ok((printed, leg.sources_under_breaks()))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_of_a_file_outside_the_source_falsify_reverts() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let outside = "tests/lib/x.ts";
    let (as_manifest, as_outside) = (not_imported("package.json"), not_imported(outside));
    let breaks: [Refusal<'_>; 2] = [
        (
            test_in("manifest"),
            break_of("package.json", "{}", &marked("{}")),
            &as_manifest,
        ),
        (
            test_in("outside"),
            break_of(
                outside,
                "export const s = 1;",
                &marked("export const s = 1;"),
            ),
            &as_outside,
        ),
    ];
    judged(&refused_lines(&breaks), |leg| {
        leg.amend_branch(&[("package.json", "{}\n"), (outside, "export const s = 1;\n")])?;
        Ok(leg.refused_each(IMPORTS, &breaks)?.1)
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_that_creates_renames_or_changes_a_mode_or_is_binary() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let block = |body: &[&str]| {
        let mut all = vec!["```diff"];
        all.extend(body);
        all.push("```");
        lines(&all)
    };
    let header = format!("diff --git a/{SOURCE} b/{SOURCE}");
    let breaks: [Refusal<'_>; 4] = [
        (
            test_in("creates"),
            block(&[
                "diff --git a/packages/a/src/n.ts b/packages/a/src/n.ts",
                "new file mode 100644",
                "--- /dev/null",
                "+++ b/packages/a/src/n.ts",
                "@@ -0,0 +1 @@",
                "+x",
            ]),
            &reshapes,
        ),
        (
            test_in("renames"),
            block(&[
                &format!("diff --git a/{SOURCE} b/packages/a/src/y.ts"),
                "similarity index 100%",
                &format!("rename from {SOURCE}"),
                "rename to packages/a/src/y.ts",
            ]),
            &reshapes,
        ),
        (
            test_in("mode"),
            block(&[&header, "old mode 100644", "new mode 100755"]),
            &reshapes,
        ),
        (
            test_in("binary"),
            block(&[
                &header,
                "index 1111111..2222222 100644",
                "Binary files a/x and b/x differ",
            ]),
            &reshapes,
        ),
    ];
    judged(&(Some(1), refused_lines(&breaks)), |leg| {
        leg.refused_each(IMPORTS, &breaks)
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_that_doesn_t_apply_to_head_saying_what_git_said_and_that_blocks_apply_as_one()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&true, |leg| {
        let v7 = "export const v = 7;";
        let commit = leg.guarded(&[break_of(SOURCE, v7, &marked(v7))])?;
        let line = leg.guard_verdict(&[], &[commit])?.line;
        Ok([
            format!(
                "the break in <0> doesn't apply to HEAD: patch failed: {SOURCE}:1; {SOURCE}: patch \
                 does not apply. All of a commit's ```diff blocks apply as one patch"
            ),
            "If git's message cleanup collapsed its blank lines, commit it with \
             --cleanup=verbatim"
                .to_owned(),
        ]
        .iter()
        .all(|part| line.contains(part.as_str())))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_guard_of_a_test_written_with_fails() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&true, |leg| {
        leg.rename_test("it(\"v\", () => {});\nit.fails(\"caps\", () => {});", None)?;
        leg.guarded(&[breaks_v()])?;
        Ok(leg
            .guard_verdict(&[], &[])?
            .line
            .contains("it is written with .fails, which inverts its result"))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_each_break_alone_on_head_reset_after_the_one_before() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let (one, two) = (format!("\"{MARK} one\";"), format!("\"{MARK} two\";"));
    let sources = vec![Some(format!("{V2} {two}")), Some(format!("{V2} {one}"))];
    judged(&(guarded_verdict(), sources), |leg| {
        leg.guarded(&[breaks_v_to(&one)])?;
        leg.guarded(&[breaks_v_to(&two)])?;
        Ok((leg.guard_verdict(&[], &[])?, leg.sources_under_breaks()))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_a_test_only_when_every_guard_naming_it_holds() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let line = format!(
        "SURVIVED {TEST} › caps (its guard doesn't hold: it passes under the break in <0>)"
    );
    judged(&(Some(1), line), |leg| {
        leg.guarded(&[breaks_v()])?;
        let harmless = leg.guarded(&[breaks_v_to("\"harmless\";")])?;
        let verdict = leg.guard_verdict(&[], &[harmless])?;
        Ok((verdict.status, verdict.line))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_on_its_own_each_test_one_break_s_guard_lines_name() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(0), true, true), |leg| {
        leg.amend_branch(&[(MOVED, &format!("{IMPORTS}it(\"caps\", () => {{}});\n"))])?;
        let moved_guard = format!("Guard: {MOVED} › caps: marks v broken");
        leg.guard_commit(&[breaks_v()], &[&guard_line(), &moved_guard], "verbatim")?;
        let both = leg.surviving(&[("STUB_EACH", "1")])?.status;
        let moved = leg
            .surviving(&[("STUB_EACH", "1"), ("STUB_FAIL_FILES", TEST)])?
            .output;
        Ok((
            both,
            moved.contains(&format!("GUARDED  {TEST} › caps")),
            moved.contains(&format!(
                "SURVIVED {MOVED} › caps (its guard doesn't hold: it passes under the break in"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_on_a_guard_naming_a_test_that_didn_t_survive_or_no_new_typescript_test() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    // The rail lists a stray with every line that names no new test.
    judged(&(Some(1), true, false, true), |leg| {
        let stray = "Guard: tests::b_is_two: a Rust test's path";
        leg.guard_commit(&[breaks_v()], &[&guard_line(), stray], "verbatim")?;
        let result = leg.against_base(&[("STUB_FAIL_IF", MARK)])?;
        Ok((
            result.status,
            result.output.contains(&format!("  {TEST} › caps (KILLED)")),
            result
                .output
                .contains(&format!("{stray} (it names no new TypeScript test)")),
            result.output.contains(&format!("{STRAYS}\n  {stray}\n")),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_on_a_guard_line_of_a_branch_with_no_new_tests() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    // The rail lists the line with every line that names no new test, a Control: as a Guard:.
    judged(&(Some(1), true, false, true), |leg| {
        let base = leg.head("HEAD")?;
        leg.guarded(&[breaks_v()])?;
        let result = leg.falsify(&["--base", &base], &[])?;
        let short: String = base.chars().take(12).collect();
        Ok((
            result.status,
            result
                .output
                .contains(&format!("falsify: no new tests between {short} and HEAD")),
            result.output.contains(&format!(
                "These Guard: lines name no new TypeScript test:\n  {}",
                guard_line()
            )),
            result
                .output
                .contains(&format!("{STRAYS}\n  {}\n", guard_line())),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_that_changes_only_comments_or_layout() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(
        &unheld("the break in <0> changes no code, only comments or layout"),
        |leg| {
            let commit = leg.guarded(&[breaks_v_to(&format!("// {MARK}"))])?;
            leg.guard_verdict(&[], &[commit])
        },
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_as_many_breaks_as_falsify_allows() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(guarded_verdict(), MAX_BREAKS), |leg| {
        for i in 0..MAX_BREAKS {
            leg.guarded(&[breaks_v_to(&format!("\"{MARK} {i}\";"))])?;
        }
        Ok((
            leg.guard_verdict(&[], &[])?,
            leg.sources_under_breaks().len(),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn counts_toward_its_cap_only_the_commits_that_carry_a_break() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(false, true), |leg| {
        for i in 0..MAX_BREAKS {
            leg.guarded(&[breaks_v_to(&format!("\"{MARK} {i}\";"))])?;
        }
        let bare = leg.guarded(&[])?;
        let output = leg.surviving(&[])?.output;
        Ok((
            output.contains("commits carry a guard's break"),
            output.contains(&format!("commit {bare} holds no ```diff block")),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_more_breaks_than_falsify_runs_before_it_installs_anything() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true, false), |leg| {
        for _ in 0..=MAX_BREAKS {
            leg.guarded(&[breaks_v()])?;
        }
        let result = leg.surviving(&[])?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "{} commits carry a guard's break, and falsify runs at most {MAX_BREAKS}",
                MAX_BREAKS + 1
            )),
            leg.log().contains("ARGS: install"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_the_checkout_s_staged_and_unstaged_changes_as_they_were() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let staged = "packages/a/src/staged.ts";
    let expected = (
        Some(0),
        format!("{staged}\n"),
        format!("{SOURCE}\n"),
        "export const v = 9;\n".to_owned(),
    );
    judged(&expected, |leg| {
        leg.guarded(&[breaks_v()])?;
        leg.write(staged, "export const s = 1;\n")?;
        leg.git(&["add", staged])?;
        leg.write(SOURCE, "export const v = 9;\n")?;
        let status = leg.guard_verdict(&[], &[])?.status;
        Ok((
            status,
            leg.git(&["diff", "--cached", "--name-only"])?,
            leg.git(&["diff", "--name-only"])?,
            std::fs::read_to_string(leg.fx.linked.join(SOURCE))?,
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn guards_a_test_that_runs_a_rust_binary_by_a_break_of_the_rust_it_is_built_from() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let main = "fn main() {}";
    judged(&(guarded_verdict(), vec![Some(marked(main))]), |leg| {
        let test = leg.branch_test(&format!(
            "{IMPORTS}const cli = \"target/release/bazhen\";\nit(\"v\", () => {{}});\n"
        ))?;
        let crate_main = "crates/bazhen/src/main.rs";
        leg.amend_branch(&[
            (crate_main, &format!("{main}\n")),
            ("crates/bazhen/Cargo.toml", "[package]\nname = \"bazhen\"\n"),
            (TEST, &test),
        ])?;
        let commit = leg.guarded(&[break_of(crate_main, main, &marked(main))])?;
        Ok((
            leg.guard_verdict(&[("STUB_FAIL_IF_RAN", MARK)], &[commit])?,
            leg.logged_under_breaks(CLI_SAID),
        ))
    })
}
