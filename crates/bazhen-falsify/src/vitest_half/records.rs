//! The branch's `Guard:` lines and TypeScript `Control:` lines, checked before a push by the checks
//! a judging run makes before its first test ([`checked_breaks`]), with nothing run. A guard that
//! can't hold fails the branch whatever its test's verdict. A control counts only for a test that
//! reverting the change gives no verdict, which only a run can tell, so a bad one is a warning.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bazhen_rails::Env;

use super::{Repo, checked_breaks, from_root, merge_base, reached_binaries, refused, targets};
use super::{started_reader, tell};
use crate::calls::Reader;
use crate::changes::reverts_of;
use crate::guards::{Break, BreakKind, BreakPlan, breaks_of, planned};
use crate::rust_half::{Records, Unjudged, git};
use crate::verdicts::set_aside_note;

/// Checks the recorded guards and TypeScript controls of the branch checked out where it runs,
/// since its merge base with `base`: what it found, and the subjects of the `Control:` lines it
/// answers for. Any other names no new TypeScript test, so it must name a Rust one.
///
/// # Errors
///
/// No merge base, or a git command or a reader of tests that failed.
pub fn check_typescript(
    rail_root: &Path,
    env: &Env,
    base: &str,
) -> Result<(Records, BTreeSet<String>), Unjudged> {
    let env = from_root(env)?;
    let here = std::env::current_dir()?;
    let top = PathBuf::from(git(&["rev-parse", "--show-toplevel"], &here, &env)?.trim_end());
    let head = git(&["rev-parse", "--verify", "HEAD^{commit}"], &top, &env)?
        .trim_end()
        .to_owned();
    let Some(base) = merge_base(&top, &env, Some(base)) else {
        return Err(refused(format!(
            "falsify: no merge base between HEAD and {base}. Fetch it, or pass --base <ref>."
        )));
    };
    let repo = Repo::new(top, rail_root, env, base, head);
    let breaks = recorded(&repo)?;
    if breaks.is_empty() {
        return Ok((Records::default(), BTreeSet::new()));
    }
    let reader = started_reader(rail_root, &repo.env, &repo.top)?;
    checked(&repo, &reader, &breaks)
}

/// The branch's commits that carry a `Guard:` or `Control:` line.
fn recorded(repo: &Repo<'_>) -> Result<Vec<Break>, Unjudged> {
    let range = format!("{}..{}", repo.base, repo.head);
    Ok(breaks_of(&repo.git(&[
        "log",
        "--format=%H%x00%B%x00",
        &range,
    ])?))
}

/// What the checks of `breaks`, the branch's, find, as [`check_typescript`] gives it.
fn checked(
    repo: &Repo<'_>,
    reader: &dyn Reader,
    breaks: &[Break],
) -> Result<(Records, BTreeSet<String>), Unjudged> {
    let subjects = breaks.iter().flat_map(|b| &b.controls);
    let mut records = Records::default();
    let Some(found) = targets(repo, reader)? else {
        records
            .refused
            .push("The corpus can't be judged, for the reason above.".to_owned());
        return Ok((records, subjects.cloned().collect()));
    };
    let named = planned(breaks, &found.tests);
    if let Some(note) = set_aside_note(&named.set_aside) {
        tell(&note);
    }
    records
        .refused
        .extend(named.guard_strays().iter().map(|line| {
        format!(
            "{line}\n  names no new TypeScript test of this branch, and only one of those can have \
             a guard. Name it as `<file> › <title>`, or drop the Guard: prefix."
        )
    }));
    let to_run: Vec<_> = found.tests.iter().chain(found.at_base()).collect();
    let reached = reached_binaries(repo, reader, &to_run, &found.by_name)?;
    let rust = !reached.wanted.is_empty() || reached.any_reads_shadow();
    let reverts = reverts_of(&found.changes, rust);
    match checked_breaks(repo, reader, &found, &reverts, &reached)? {
        Ok(planned) => {
            for plan in &planned.plans {
                tell_refusals(plan, &mut records);
            }
        }
        Err(why) => records
            .refused
            .push(why.trim_start_matches("falsify: ").to_owned()),
    }
    let taken = subjects.filter(|s| !named.unmatched.contains(s));
    Ok((records, taken.cloned().collect()))
}

/// Adds to `records` why `plan`'s break can't run, one line for the tests that share a reason.
fn tell_refusals(plan: &BreakPlan, records: &mut Records) {
    let mut by_reason: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (test, why) in &plan.refusals {
        by_reason
            .entry(why)
            .or_default()
            .push(format!("{} › {}", test.file, test.title));
    }
    for (why, tests) in by_reason {
        let said = format!(
            "{}: the {} of {}\n  {why}",
            plan.short(),
            plan.kind.word(),
            tests.join(", ")
        );
        match plan.kind {
            BreakKind::Guard => records.refused.push(said),
            BreakKind::Control => records.warned.push(format!(
                "{said}\n  It fails CI's falsify unless reverting the change already judges the \
                 test."
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs;
    use std::process::Command;

    use super::*;
    use crate::served::{ANSWER_WAIT, Served};

    const SOURCE: &str = "packages/p/src/a.ts";
    const TEST: &str = "packages/p/src/a.test.ts";
    const WEB: &str = "apps/web/src/w.test.ts";
    const NEW: &str = "packages/p/src/a.test.ts › gives one";

    /// A repository whose branch changes `a.ts` and adds a test of it, and a web test.
    struct Fixture {
        dir: PathBuf,
        env: Env,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            // A folder it can't delete is only space in the temporary folder.
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    impl Fixture {
        fn new(name: &str) -> Result<Self, Unjudged> {
            let dir = std::env::temp_dir()
                .join(format!("falsify-ts-records-{name}-{}", std::process::id()));
            let env: Env = ["PATH", "HOME"]
                .iter()
                .filter_map(|k| Some((OsString::from(k), std::env::var_os(k)?)))
                .chain([
                    ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
                    ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
                ])
                .collect();
            let fx = Self { dir, env };
            fx.write("packages/p/package.json", "{ \"name\": \"p\" }\n")?;
            fx.write(SOURCE, "export const a = () => 0;\n")?;
            fx.write("packages/p/src/b.ts", "export const b = () => 1;\n")?;
            fx.git(&["init", "--quiet", "--initial-branch=main"])?;
            fx.git(&["config", "user.name", "Falsify Test"])?;
            fx.git(&["config", "user.email", "falsify@example.com"])?;
            fx.git(&["add", "."])?;
            fx.git(&["commit", "--quiet", "-m", "base"])?;
            fx.git(&["checkout", "--quiet", "-b", "work"])?;
            fx.write(SOURCE, "export const a = () => 1;\n")?;
            let test = "import { expect, it } from \"vitest\";\nimport { a } from \"./a.ts\";\n\nit(\"gives one\", () => {\n  expect(a()).toBe(1);\n});\n";
            fx.write(TEST, test)?;
            fx.write(WEB, &test.replace("./a.ts", "./w.ts"))?;
            fx.git(&["add", "."])?;
            fx.git(&["commit", "--quiet", "-m", "a new test"])?;
            Ok(fx)
        }

        fn write(&self, path: &str, text: &str) -> Result<(), Unjudged> {
            let path = self.dir.join(path);
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            Ok(fs::write(path, text)?)
        }

        fn git(&self, args: &[&str]) -> Result<String, Unjudged> {
            git(args, &self.dir, &self.env)
        }

        /// Commits `lines` with a break of `broken` alone, and what the check then says.
        fn records(
            &self,
            broken: &str,
            lines: &str,
        ) -> Result<(Records, BTreeSet<String>), Unjudged> {
            let name = if broken == SOURCE { "a" } else { "b" };
            let message = format!(
                "break\n\n```diff\n--- a/{broken}\n+++ b/{broken}\n@@ -1 +1 @@\n-export const \
                 {name} = () => 1;\n+export const {name} = () => 2;\n```\n\n{lines}\n"
            );
            self.git(&[
                "commit",
                "--quiet",
                "--allow-empty",
                "--cleanup=verbatim",
                "-m",
                &message,
            ])?;
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let mut serve = Command::new("node");
            serve
                .arg(root.join("scripts/falsify-serve.ts"))
                .arg("--serve")
                .current_dir(&root);
            let reader = Served::start(serve, ANSWER_WAIT)?;
            let base = self.git(&["rev-parse", "main"])?.trim_end().to_owned();
            let head = self.git(&["rev-parse", "HEAD"])?.trim_end().to_owned();
            let repo = Repo::new(self.dir.clone(), &root, self.env.clone(), base, head);
            checked(&repo, &reader, &recorded(&repo)?)
        }
    }

    #[test]
    fn refuses_a_guard_whose_break_its_test_doesnt_import_and_takes_one_it_does()
    -> Result<(), Unjudged> {
        let fx = Fixture::new("guard")?;
        let (good, _) = fx.records(SOURCE, &format!("Guard: {NEW}"))?;
        assert_eq!(good, Records::default());
        let (bad, _) = fx.records("packages/p/src/b.ts", &format!("Guard: {NEW}"))?;
        assert!(
            matches!(bad.refused.as_slice(), [one] if one.contains(NEW)
                && one.contains("packages/p/src/b.ts")),
            "{bad:?}"
        );
        Ok(())
    }

    #[test]
    fn only_warns_of_a_control_whose_break_its_test_doesnt_import() -> Result<(), Unjudged> {
        let fx = Fixture::new("control")?;
        let subject = format!("{NEW}: gave two");
        let (said, taken) = fx.records(
            "packages/p/src/b.ts",
            &format!("Control: {subject} -> expected 1"),
        )?;
        assert!(
            matches!(said.warned.as_slice(), [one] if one.contains("packages/p/src/b.ts")),
            "{said:?}"
        );
        assert_eq!((said.refused, taken), (Vec::new(), [subject].into()));
        Ok(())
    }

    #[test]
    fn answers_for_a_web_tests_control_unchecked_and_leaves_one_naming_no_typescript_test()
    -> Result<(), Unjudged> {
        let fx = Fixture::new("web")?;
        let web = format!("{WEB} › gives one: gave two");
        let (said, taken) = fx.records(
            "packages/p/src/b.ts",
            &format!("Control: {web} -> expected 1\nControl: tests::new: gave two -> expected 1"),
        )?;
        assert_eq!((said, taken), (Records::default(), [web].into()));
        Ok(())
    }

    #[test]
    fn refuses_a_guard_that_names_no_new_test() -> Result<(), Unjudged> {
        let fx = Fixture::new("stray")?;
        let (said, _) = fx.records(SOURCE, "Guard: packages/p/src/a.test.ts › gives two")?;
        assert!(
            matches!(said.refused.as_slice(), [one] if one.contains("gives two")
                && one.contains("names no new TypeScript test")),
            "{said:?}"
        );
        Ok(())
    }

    #[test]
    fn refuses_a_commit_that_holds_a_guard_and_a_control() -> Result<(), Unjudged> {
        let fx = Fixture::new("mixed")?;
        let lines = format!("Guard: {NEW}\nControl: tests::new: gave two -> expected 1");
        let (said, _) = fx.records(SOURCE, &lines)?;
        assert!(
            matches!(said.refused.as_slice(), [one] if one.contains("both Guard: and Control:")),
            "{said:?}"
        );
        Ok(())
    }
}
