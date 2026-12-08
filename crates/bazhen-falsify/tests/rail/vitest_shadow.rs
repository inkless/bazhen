//! The vitest half's cases of a new test that reads the protocol's shadow, which only
//! `make rust-schema-check` writes, judged as `vitest_half`'s are. The fixture's Makefile writes
//! the shadow as the Rust protocol it finds says, and the stub vitest reads it.

use crate::fixture::{Outcome, Result, lines};
use crate::vitest_guards::{MARK, break_of, marked};
use crate::vitest_half::{Leg, in_order, judged, leftovers_of};

const PROTOCOL: &str = "crates/bazhen-protocol/src/lib.rs";
const OTHER_CRATE: &str = "crates/other/src/lib.rs";
const GEN: &str = "packages/protocol/src/gen/protocol.ts";
const GEN_NEW: &str = "export const gen = \"new\";";
const SHADOW_TEST: &str = "packages/protocol/src/shadow.test.ts";
const CORPUS: &str = "target/protocol-shadow/corpus.json";
const READS_CORPUS: &str = "const CORPUS = new URL(\"../../../target/protocol-shadow/corpus.json\", \
                            import.meta.url);\n";
const IMPORTS_GEN: &str = "import { gen } from \"./gen/protocol.ts\";\n";
const FROM_BASE: &str = "READ target/protocol-shadow/corpus.json: SCHEMA FROM: pub fn old() {}";
const FROM_HEAD: &str = "READ target/protocol-shadow/corpus.json: SCHEMA FROM: pub fn new() {}";

/// As the repository's own does, through `cargo xtask schema --check`: writes the shadow from the
/// Rust protocol, or with `STUB_FAIL_SCHEMA` fails before it writes anything.
fn makefile() -> String {
    lines(&[
        "rust-schema-check:",
        "\techo \"SCHEMA IN $$(pwd)\" >> \"$$STUB_LOG\"",
        "\tif [ -n \"$${STUB_FAIL_SCHEMA:-}\" ]; then i=1; while [ $$i -le 25 ]; do \
         echo \"schema line $$i\" >&2; i=$$((i + 1)); done; exit 1; fi",
        "\tmkdir -p target/protocol-shadow",
        "\t{ printf 'SCHEMA FROM: '; cat crates/bazhen-protocol/src/lib.rs; } > \
         target/protocol-shadow/corpus.json",
    ])
}

impl Leg {
    /// Commits the Rust protocol, another crate, the generated zod and the Makefile as the base
    /// has them, then a branch that changes each of `changed` and adds a test that reads the
    /// shadow after `imports`; the base's commit.
    fn protocol_branch(&self, changed: &[(&str, &str)], imports: &str) -> Result<String> {
        let makefile = makefile();
        let tree = [
            (PROTOCOL, "pub fn old() {}\n"),
            (
                "crates/bazhen-protocol/Cargo.toml",
                "[package]\nname = \"bazhen-protocol\"\n",
            ),
            (OTHER_CRATE, "pub fn f() { old }\n"),
            ("crates/other/Cargo.toml", "[package]\nname = \"other\"\n"),
            (GEN, "export const gen = \"old\";\n"),
            ("Makefile", makefile.as_str()),
        ];
        for (path, text) in tree {
            self.write(path, text)?;
        }
        let mut add = vec!["add"];
        add.extend(tree.iter().map(|(path, _)| *path));
        self.git(&add)?;
        self.git(&["commit", "--quiet", "-m", "feat: protocol1"])?;
        let base = self.head("HEAD")?;
        let mut add = vec!["add", SHADOW_TEST];
        for (path, text) in changed {
            self.write(path, text)?;
            add.push(path);
        }
        let test = self.branch_test(&format!("{imports}{READS_CORPUS}"))?;
        self.write(SHADOW_TEST, &test)?;
        self.git(&add)?;
        self.git(&["commit", "--quiet", "-m", "feat: protocol2"])?;
        Ok(base)
    }

    /// falsify against `base`, the stub vitest running the test that reads the shadow, which
    /// passes but for what `extra` sets.
    fn judge_shadow(&mut self, base: &str, extra: &[(&str, &str)]) -> Result<Outcome> {
        let stub = [
            ("STUB_SOURCE", PROTOCOL),
            ("STUB_TEST", SHADOW_TEST),
            ("STUB_READS", CORPUS),
            ("STUB_STATUS", "passed"),
        ];
        self.falsify(&["--base", base], &[&stub[..], extra].concat())
    }

    /// The branch `protocol_branch` makes, judged by `judge_shadow`.
    fn change_protocol(
        &mut self,
        changed: &[(&str, &str)],
        imports: &str,
        extra: &[(&str, &str)],
    ) -> Result<Outcome> {
        let base = self.protocol_branch(changed, imports)?;
        self.judge_shadow(&base, extra)
    }
}

const NEW_PROTOCOL: (&str, &str) = (PROTOCOL, "pub fn new() {}\n");

/// The guard of the shadow's test, by the break in `block`, in a commit on the branch; its short
/// name.
fn guard(leg: &Leg, block: String) -> Result<String> {
    let line = format!("Guard: {SHADOW_TEST} › caps: breaks what it reads");
    leg.guard_commit(&[block], &[&line], "verbatim")
}

/// Whether falsify said a verdict on any test.
fn gave_a_verdict(output: &str) -> bool {
    ["KILLED", "SURVIVED", "INVALID", "GUARDED"]
        .iter()
        .any(|v| output.contains(v))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_it_against_the_shadow_generated_from_the_base_s_rust() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(0), true, true, false, true), |leg| {
        let fails_on_base = [("STUB_FAIL_IF_RAN", "pub fn old")];
        let result = leg.change_protocol(&[NEW_PROTOCOL], "", &fails_on_base)?;
        let log = leg.log();
        let worktrees = format!("SCHEMA IN {}/bz-falsify-", leg.fx.tmp.display());
        Ok((
            result.status,
            result
                .output
                .contains(&format!("KILLED   {SHADOW_TEST} › caps")),
            log.contains(FROM_BASE),
            log.contains("MISSING"),
            log.contains(&worktrees),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_when_it_passes_against_the_base_s_shadow() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true, true), |leg| {
        let result = leg.change_protocol(&[NEW_PROTOCOL], "", &[])?;
        Ok((
            result.status,
            result
                .output
                .contains(&format!("SURVIVED {SHADOW_TEST} › caps")),
            leg.log().contains(FROM_BASE),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_it_as_unrelated_when_it_passes_and_the_rust_that_changed_isn_t_what_the_shadow_is_from()
-> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        let other = (OTHER_CRATE, "pub fn f() { new }\n");
        let result = leg.change_protocol(&[other], "", &[])?;
        Ok((
            result.status,
            result.output.contains(&format!(
                "INVALID  {SHADOW_TEST} › caps (passed; unrelated to the source change)"
            )),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn generates_no_shadow_for_a_branch_whose_tests_don_t_read_it() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(0), false), |leg| {
        let result = leg.against_base(&[])?;
        Ok((result.status, leg.log().contains("SCHEMA IN")))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_without_a_verdict_when_the_shadow_won_t_generate() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(
        &(Some(1), true, true, false, false, Vec::<String>::new()),
        |leg| {
            let result = leg.change_protocol(&[NEW_PROTOCOL], "", &[("STUB_FAIL_SCHEMA", "1")])?;
            Ok((
                result.status,
                result.output.contains("`make rust-schema-check` failed"),
                result.output.contains("  schema line 25"),
                gave_a_verdict(&result.output),
                leg.log().contains("VITEST:"),
                leftovers_of(leg)?,
            ))
        },
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_its_breaks_against_the_shadow_generated_from_head_s_rust() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(0), true, true), |leg| {
        let gen_new = format!("{GEN_NEW}\n");
        let base = leg.protocol_branch(&[NEW_PROTOCOL, (GEN, &gen_new)], IMPORTS_GEN)?;
        guard(leg, break_of(GEN, GEN_NEW, &marked(GEN_NEW)))?;
        let result = leg.judge_shadow(&base, &[("STUB_FAIL_IF", MARK)])?;
        Ok((
            result.status,
            result
                .output
                .contains(&format!("GUARDED  {SHADOW_TEST} › caps")),
            in_order(&leg.log(), &[FROM_BASE, FROM_HEAD]),
        ))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_break_of_rust_for_a_test_that_reads_the_shadow_and_says_what_to_break() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    judged(&(Some(1), true), |leg| {
        let gen_new = format!("{GEN_NEW}\n");
        let base = leg.protocol_branch(&[NEW_PROTOCOL, (GEN, &gen_new)], IMPORTS_GEN)?;
        guard(
            leg,
            break_of(PROTOCOL, "pub fn new() {}", "pub fn new() { BROKEN }"),
        )?;
        let result = leg.judge_shadow(&base, &[])?;
        Ok((
            result.status,
            result.output.contains(
                "crates/bazhen-protocol/src/lib.rs is Rust, and the test reads \
                 target/protocol-shadow/",
            ),
        ))
    })
}
