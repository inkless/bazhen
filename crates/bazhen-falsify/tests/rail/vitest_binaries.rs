//! The vitest half's cases of a new test that runs a Rust binary, judged as `vitest_half`'s are: a
//! branch with a new CLI test, and with a new test that runs a binary. The stub cargo builds each
//! binary as a script that says the source it was built from, and the stub vitest runs each one in
//! the worktree's `target/`.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use crate::fixture::{Outcome, Result};
use crate::vitest_half::{Leg, in_order, judged, leftovers_of};

pub(crate) const CLI_MAIN: &str = "crates/bazhen/src/main.rs";
pub(crate) const CLI_TEST: &str = "tests/cli/x.test.ts";
pub(crate) const OTHER_CRATE: &str = "crates/holder/src/lib.rs";
/// How the rail's stub logs the source the CLI built in the worktree a test runs in was built
/// from, which follows it.
pub(crate) const CLI_SAID: &str = "RAN target/release/bazhen: BUILT FROM: ";
const HOOK_MAIN: &str = "crates/bazhen-hook/src/main.rs";
const HOOK_HELPER: &str = "apps/daemon/src/mailbox/hook-command.ts";
const HOOK_TEST: &str = "apps/daemon/src/mailbox/hook.medium.test.ts";
const HOOK_URL: &str = "new URL(\"../../../../target/release/bazhen-hook\", import.meta.url)";
const HOOK_IMPORT: &str = "import { hook } from \"./hook-command.ts\";\n";

/// How a hook case's branch reaches the hook: the new test's own imports, the helper's path to
/// the binary, and files the branch adds.
struct Hook<'a> {
    imports: &'a str,
    helper: &'a str,
    added: &'a [(&'a str, &'a str)],
}

const HOOK: Hook<'static> = Hook {
    imports: HOOK_IMPORT,
    helper: HOOK_URL,
    added: &[],
};

impl Leg {
    /// Commits `tree` as the base has it, then `changed` as `new`, `added`, and `test` with the
    /// branch's `caps` test after `imports`, and runs falsify against that first commit, the stub
    /// showing the first file of `tree`.
    fn change_rust(
        &mut self,
        tree: &[(&str, &str)],
        (changed, new): (&str, &str),
        added: &[(&str, &str)],
        (test, imports): (&str, &str),
        extra: &[(&str, &str)],
    ) -> Result<Outcome> {
        for (path, text) in tree {
            self.write(path, text)?;
        }
        let mut add = vec!["add"];
        add.extend(tree.iter().map(|(path, _)| *path));
        self.git(&add)?;
        self.git(&["commit", "--quiet", "-m", "feat: rust1"])?;
        let base = self.head("HEAD")?;
        self.write(changed, new)?;
        for (path, text) in added {
            self.write(path, text)?;
        }
        let branch_test = self.branch_test(imports)?;
        self.write(test, &branch_test)?;
        let mut add = vec!["add", changed, test];
        add.extend(added.iter().map(|(path, _)| *path));
        self.git(&add)?;
        self.git(&["commit", "--quiet", "-m", "feat: rust2"])?;
        let source = tree.first().map_or("", |(path, _)| *path);
        let stub = [("STUB_SOURCE", source), ("STUB_TEST", test)];
        self.falsify(&["--base", &base], &[&stub[..], extra].concat())
    }

    /// Commits the CLI's crate, another crate and a lockfile, then a change to `changed` and the
    /// files `added` with a new CLI test, and runs falsify against the first commit.
    pub(crate) fn change_cli(
        &mut self,
        changed: &str,
        extra: &[(&str, &str)],
        added: &[(&str, &str)],
    ) -> Result<Outcome> {
        let tree = [
            (CLI_MAIN, "fn main() { old }\n"),
            ("crates/bazhen/Cargo.toml", "[package]\nname = \"bazhen\"\n"),
            (OTHER_CRATE, "pub fn f() { old }\n"),
            ("crates/holder/Cargo.toml", "[package]\nname = \"holder\"\n"),
            ("Cargo.lock", "version = 4\n"),
            (
                "tests/cli/cli.ts",
                "export const CLI = join(repo, \"target/release/bazhen\");\n",
            ),
        ];
        let test = (CLI_TEST, "import { scene } from \"./cli.ts\";\n");
        let change = (changed, "fn main() { new }\n");
        self.change_rust(&tree, change, added, test, extra)
    }

    /// Commits the hook's crate, a crate without a binary, a daemon helper naming the hook's
    /// binary as `hook.helper` and another crate's binary, then a change to `changed` and a new
    /// test whose own imports are `hook.imports`, and runs falsify against the first commit.
    fn change_hook(
        &mut self,
        changed: &str,
        extra: &[(&str, &str)],
        hook: &Hook<'_>,
    ) -> Result<Outcome> {
        let helper = format!("export const hook = {};\n", hook.helper);
        let tree = [
            (HOOK_MAIN, "fn main() { old hook }\n"),
            (
                "crates/bazhen-hook/Cargo.toml",
                "[package]\nname = \"bazhen-hook\"\n",
            ),
            (OTHER_CRATE, "pub fn f() { old }\n"),
            ("crates/holder/Cargo.toml", "[package]\nname = \"holder\"\n"),
            (HOOK_HELPER, &helper),
            (
                "apps/daemon/src/mailbox/via.ts",
                "export { hook } from \"./hook-command.ts\";\n",
            ),
            (
                "apps/daemon/package.json",
                r#"{"name":"@bazhen/daemon","exports":{"./hook":"./src/mailbox/hook-command.ts"}}"#,
            ),
            (
                "crates/bazhen-peer/Cargo.toml",
                "[package]\nname = \"bazhen-peer\"\n",
            ),
            ("crates/bazhen-peer/src/main.rs", "fn main() { peer }\n"),
        ];
        let test = (HOOK_TEST, hook.imports);
        let change = (changed, "fn main() { new hook }\n");
        self.change_rust(&tree, change, hook.added, test, extra)
    }

    /// The temporary worktrees' folder, as a run's log names it: `<tmp>/bz-falsify-`.
    fn worktrees(&self) -> String {
        format!("{}/bz-falsify-", self.fx.tmp.display())
    }
}

/// Whether `log` has a line `<start><one path segment><end>`.
fn has_line_around(log: &str, start: &str, end: &str) -> bool {
    log.lines().any(|line| {
        line.strip_prefix(start)
            .and_then(|rest| rest.strip_suffix(end))
            .is_some_and(|segment| !segment.is_empty() && !segment.contains('/'))
    })
}

/// Each of the log's `BUILD:` lines, up to and including its first ` in `.
fn builds(log: &str) -> Vec<String> {
    log.lines()
        .filter(|l| l.starts_with("BUILD: "))
        .filter_map(|l| l.find(" in ").and_then(|at| l.get(..at + " in ".len())))
        .map(str::to_owned)
        .collect()
}

/// Whether falsify said a verdict on any test.
fn gave_a_verdict(output: &str) -> bool {
    ["KILLED", "SURVIVED", "INVALID"]
        .iter()
        .any(|v| output.contains(v))
}

// on a branch with a new CLI test

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_it_against_the_cli_built_from_the_base_s_rust() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(0), true, true, true, false), |leg| {
        let result = leg.change_cli(CLI_MAIN, &[], &[])?;
        let log = leg.log();
        let worktrees = leg.worktrees();
        let target = format!(" to {}/target/falsify", leg.fx.linked.display());
        Ok((
            result.status,
            result
                .output
                .contains(&format!("KILLED   {CLI_TEST} › caps")),
            has_line_around(
                &log,
                &format!(
                    "BUILD: build --quiet --locked --profile release -p bazhen --bin bazhen in \
                     {worktrees}"
                ),
                &target,
            ),
            log.contains(&format!("{CLI_SAID}fn main() {{ old }}")),
            log.contains("{ new }"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_when_it_passes_against_the_base_s_cli() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        let result = leg.change_cli(CLI_MAIN, &[("STUB_STATUS", "passed")], &[])?;
        Ok((
            result.status,
            result
                .output
                .contains(&format!("SURVIVED {CLI_TEST} › caps")),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_it_as_unrelated_when_it_passes_and_the_cli_isn_t_built_from_the_rust_that_changed()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        let result = leg.change_cli(OTHER_CRATE, &[("STUB_STATUS", "passed")], &[])?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "INVALID  {CLI_TEST} › caps (passed; unrelated to the source change)"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn builds_the_base_s_cli_on_a_branch_that_adds_a_crate() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(0), true, true), |leg| {
        let added = [
            ("crates/new/Cargo.toml", "[package]\nname = \"new\"\n"),
            ("crates/new/src/lib.rs", "\n"),
        ];
        let result = leg.change_cli(CLI_MAIN, &[], &added)?;
        Ok((
            result.status,
            result
                .output
                .contains(&format!("KILLED   {CLI_TEST} › caps")),
            leg.log().contains("BUILT FROM: fn main() { old }"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_it_as_unrelated_when_it_passes_and_only_the_workspace_s_lockfile_changed() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        let result = leg.change_cli("Cargo.lock", &[("STUB_STATUS", "passed")], &[])?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "INVALID  {CLI_TEST} › caps (passed; unrelated to the source change)"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_without_a_verdict_when_cargo_s_record_names_no_source_in_the_tree() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true, false), |leg| {
        let extra = [("STUB_RELATIVE_DEPINFO", "1"), ("STUB_STATUS", "passed")];
        let result = leg.change_cli(CLI_MAIN, &extra, &[])?;
        Ok((
            result.status,
            result.output.contains("names no file under"),
            gave_a_verdict(&result.output),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_without_a_verdict_naming_cargo_s_error_when_the_base_s_cli_won_t_build() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(
        &(Some(1), true, true, false, false, Vec::<String>::new()),
        |leg| {
            let result = leg.change_cli(CLI_MAIN, &[("STUB_FAIL_BUILD", "1")], &[])?;
            Ok((
                result.status,
                result
                    .output
                    .contains("cargo said:\n  error[E0425]: cannot find value `x`"),
                result.output.contains("  context line 25"),
                gave_a_verdict(&result.output),
                leg.log().contains("ARGS: exec"),
                leftovers_of(leg)?,
            ))
        },
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_without_a_verdict_when_the_build_leaves_no_record_of_what_it_was_built_from() -> Result<()>
{
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(0), Some(1), true, false), |leg| {
        // The run before leaves its record behind, naming its own worktree.
        let first = leg.change_cli(CLI_MAIN, &[], &[])?.status;
        let base = leg.head("HEAD~1")?;
        let extra = [
            ("STUB_SOURCE", CLI_MAIN),
            ("STUB_TEST", CLI_TEST),
            ("STUB_NO_DEPINFO", "1"),
            ("STUB_STATUS", "passed"),
        ];
        let result = leg.falsify(&["--base", &base], &extra)?;
        Ok((
            first,
            result.status,
            result.output.contains("cargo wrote no dep-info"),
            gave_a_verdict(&result.output),
        ))
    })
}

// on a branch with a new test that runs a binary

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_it_with_the_base_s_binary_where_the_test_looks_for_it_and_kills_it_on_a_failure()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(0), true, true, false), |leg| {
        let result = leg.change_hook(HOOK_MAIN, &[], &HOOK)?;
        let log = leg.log();
        Ok((
            result.status,
            result
                .output
                .contains(&format!("KILLED   {HOOK_TEST} › caps")),
            log.contains("RAN target/release/bazhen-hook: BUILT FROM: fn main() { old hook }"),
            log.contains("new hook"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_when_it_passes_against_the_base_s_binary() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        let result = leg.change_hook(HOOK_MAIN, &[("STUB_STATUS", "passed")], &HOOK)?;
        Ok((
            result.status,
            result
                .output
                .contains(&format!("SURVIVED {HOOK_TEST} › caps")),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_it_as_unrelated_when_it_passes_and_its_binary_isn_t_built_from_the_rust_that_changed()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        let result = leg.change_hook(OTHER_CRATE, &[("STUB_STATUS", "passed")], &HOOK)?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "INVALID  {HOOK_TEST} › caps (passed; unrelated to the source change)"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn builds_a_binary_the_test_reaches_only_through_an_import_s_import_without_relating_it()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true, true), |leg| {
        let hook = Hook {
            imports: "import { hook } from \"./via.ts\";\n",
            ..HOOK
        };
        let result = leg.change_hook(HOOK_MAIN, &[("STUB_STATUS", "passed")], &hook)?;
        Ok((
            result.status,
            leg.log()
                .contains("RAN target/release/bazhen-hook: BUILT FROM: fn main() { old hook }"),
            result.output.contains(&format!(
                "INVALID  {HOOK_TEST} › caps (passed; unrelated to the source change)"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_a_failure_for_no_verdict_when_the_test_reaches_a_binary_the_base_doesn_t_build()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        let hook = Hook {
            helper: "new URL(\"../../../../target/release/bazhen-new\", import.meta.url)",
            added: &[
                (
                    "crates/bazhen-new/Cargo.toml",
                    "[package]\nname = \"bazhen-new\"\n",
                ),
                ("crates/bazhen-new/src/main.rs", "fn main() {}\n"),
            ],
            ..HOOK
        };
        let result = leg.change_hook(HOOK_MAIN, &[], &hook)?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "INVALID  {HOOK_TEST} › caps (failed; the base builds no target/release/bazhen-new)"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn builds_only_the_profiles_the_test_reaches_a_binary_in() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = (
        Some(0),
        vec![
            "BUILD: build --quiet --locked --profile dev -p bazhen-hook --bin bazhen-hook in "
                .to_owned(),
        ],
        true,
    );
    judged(&expected, |leg| {
        let hook = Hook {
            helper: "new URL(\"../../../../target/debug/bazhen-hook\", import.meta.url)",
            ..HOOK
        };
        let result = leg.change_hook(HOOK_MAIN, &[], &hook)?;
        let log = leg.log();
        Ok((
            result.status,
            builds(&log),
            log.contains("RAN target/debug/bazhen-hook: BUILT FROM: fn main() { old hook }"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn builds_only_the_binaries_the_test_reaches_not_the_rest_of_the_workspace_s() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let expected = (
        Some(0),
        vec![
            "BUILD: build --quiet --locked --profile release -p bazhen-hook --bin bazhen-hook in "
                .to_owned(),
        ],
        false,
    );
    judged(&expected, |leg| {
        let result = leg.change_hook(HOOK_MAIN, &[], &HOOK)?;
        let log = leg.log();
        Ok((
            result.status,
            builds(&log),
            log.contains("RAN target/release/bazhen-peer"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn follows_a_workspace_package_s_export_to_the_binary_its_file_names() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true, true), |leg| {
        let hook = Hook {
            imports: "import { hook } from \"@bazhen/daemon/hook\";\n",
            ..HOOK
        };
        let result = leg.change_hook(HOOK_MAIN, &[("STUB_STATUS", "passed")], &hook)?;
        Ok((
            result.status,
            result
                .output
                .contains(&format!("SURVIVED {HOOK_TEST} › caps")),
            leg.log()
                .contains("RAN target/release/bazhen-hook: BUILT FROM: fn main() { old hook }"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_without_a_verdict_when_cargo_can_t_list_the_base_s_binaries() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true, false, false), |leg| {
        let result = leg.change_hook(HOOK_MAIN, &[("STUB_FAIL_METADATA", "1")], &HOOK)?;
        Ok((
            result.status,
            result.output.contains("couldn't list the base's binaries"),
            gave_a_verdict(&result.output),
            leg.log().contains("BUILD:"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn builds_nothing_for_a_path_into_target_that_names_no_crate_s_binary() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true, false), |leg| {
        let hook = Hook {
            helper: "new URL(\"../../../../target/release/fixture\", import.meta.url)",
            ..HOOK
        };
        let result = leg.change_hook(HOOK_MAIN, &[], &hook)?;
        Ok((
            result.status,
            result
                .output
                .contains("This branch adds tests but no source change to revert."),
            leg.log().contains("BUILD:"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ignores_a_binary_an_earlier_build_left_behind_and_its_record() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(0), true, false), |leg| {
        let linked = leg.fx.linked.clone();
        let stale = linked.join("target/falsify/debug/stale");
        leg.write("target/falsify/debug/stale", "#!/bin/sh\necho \"STALE\"\n")?;
        fs::set_permissions(&stale, fs::Permissions::from_mode(0o755))?;
        leg.write(
            "target/falsify/debug/stale.d",
            &format!("{}: {}/{HOOK_MAIN}\n", stale.display(), linked.display()),
        )?;
        let result = leg.change_hook(HOOK_MAIN, &[], &HOOK)?;
        let log = leg.log();
        Ok((
            result.status,
            log.contains("RAN target/release/bazhen-hook:"),
            log.contains("STALE"),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_cargo_config_in_cargo_home_before_it_builds_the_base_s_binaries() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(
        &(Some(1), true, false, false, Vec::<String>::new()),
        |leg| {
            let config = leg.fx.root.join("cargo-home/config.toml");
            crate::fixture::write(
                &leg.fx.root,
                "cargo-home/config.toml",
                "[env]\nFALSIFY_FIXTURE = \"1\"\n",
            )?;
            // A branch of TypeScript alone, so the Rust half's own check of the config never runs.
            let result = leg.change_hook("apps/daemon/src/mailbox/via.ts", &[], &HOOK)?;
            let log = leg.log();
            Ok((
                result.status,
                in_order(
                    &result.output,
                    &[
                        "cargo would read this config while it builds the base's binaries",
                        &format!("{} sets", config.display()),
                    ],
                ),
                log.contains("BUILD:"),
                gave_a_verdict(&result.output),
                leftovers_of(leg)?,
            ))
        },
    )
}
