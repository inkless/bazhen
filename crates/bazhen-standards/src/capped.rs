//! Every command that starts tests runs them under the capped rail, at caps small enough to bite
//! (docs/standards/testing.md § Memory and time caps), and only a target that counts its tests'
//! memory kills passes the flag that keeps one from failing the run.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex_automata::meta::Regex;

use crate::finding::Finding;
use crate::pattern::{found, groups, regex, unbuilt};

/// capped's flag that counts a memory kill as a test's outcome rather than failing the run
/// (crates/bazhen-capped/src/args.rs).
pub const COUNTED_KILLS_FLAG: &str = "--memory-kills-counted";

/// The largest caps a step may take, in GiB and minutes: above them a cap is too big to bite.
pub const MAX_CAP: (u32, u32) = (24, 120);

/// What starts tests: vitest, playwright, nextest, cargo-mutants, cargo-fuzz, cargo test and bench,
/// and the scripts that run one of those.
const TEST_RUNNER: &str = concat!(
    r"\b(?:vitest|playwright|cargo-(?:nextest|mutants|fuzz)",
    r"|cargo\s+(?:\+\S+\s+)?(?:test|bench|nextest|mutants|fuzz)",
    r"|(?:cargo|xtask\.sh) xtask gate test",
    r"|xtask\.sh (?:bench-hook|bench-engine|falsify|holder-mutants|test-real))\b",
);
const CAPPED_STEP: &str = r"^(?:\.\./)*scripts/xtask\.sh capped --memory (\d+)G --time (\d+)m(?: --memory-kills-counted)? -- \S";

struct Patterns {
    test_runner: Regex,
    capped_step: Regex,
}

static PATTERNS: LazyLock<Result<Patterns, String>> = LazyLock::new(|| {
    Ok(Patterns {
        test_runner: regex(TEST_RUNNER)?,
        capped_step: regex(CAPPED_STEP)?,
    })
});

/// Whether `script` joins its steps with anything but `&&`: a `|`, `;`, lone `&`, line break,
/// backtick or `$(` could run a step round its cap.
fn joins_otherwise(script: &str) -> bool {
    let bytes = script.as_bytes();
    script.contains("$(")
        || bytes.iter().enumerate().any(|(i, b)| match b {
            b'|' | b';' | b'\n' | b'\r' | b'`' => true,
            b'&' => {
                let before = i.checked_sub(1).and_then(|j| bytes.get(j));
                before != Some(&b'&') && bytes.get(i + 1) != Some(&b'&')
            }
            _ => false,
        })
}

/// Why the Makefile's target `name`, whose command reads as `script` to its shell, would start
/// tests without a cap or with one too big to bite, or would let a memory kill pass where
/// `counts_kills` doesn't list it, or would fail one where it does.
pub fn failures(
    file: &str,
    name: &str,
    script: &str,
    counts_kills: &BTreeSet<String>,
) -> Vec<Finding> {
    let p = match &*PATTERNS {
        Ok(p) => p,
        Err(why) => return vec![unbuilt("capped", why)],
    };
    let mut out = Vec::new();
    let counts = counts_kills.contains(name);
    let passes_flag = script.contains(COUNTED_KILLS_FLAG);
    if passes_flag && !counts {
        out.push(Finding::new(
            "makefile.counted-kills",
            file,
            format!(
                "the \"{name}\" target passes capped `{COUNTED_KILLS_FLAG}`, which only a target that \
                 counts its tests' memory kills may (COUNTED_KILLS_TARGETS in standards/tests.toml): \
                 anywhere else a memory kill fails the run."
            ),
        ));
    }
    if counts && !passes_flag {
        out.push(Finding::new(
            "makefile.counted-kills-missing",
            file,
            format!(
                "the \"{name}\" target is in COUNTED_KILLS_TARGETS (standards/tests.toml), so it runs \
                 under capped `{COUNTED_KILLS_FLAG}`: without it, the first memory kill it means to \
                 count fails the run."
            ),
        ));
    }
    if !found(&p.test_runner, script) {
        return out;
    }
    if joins_otherwise(script) {
        out.push(Finding::new(
            "makefile.capped-joins",
            file,
            format!(
                "the \"{name}\" target starts tests, so it joins its steps with `&&` alone: a `|`, \
                 `;`, `&`, line break or command substitution could run one round its cap."
            ),
        ));
        return out;
    }
    for step in script.split("&&").map(str::trim) {
        if !found(&p.test_runner, step) {
            continue;
        }
        let Some(caps) = groups(&p.capped_step, step) else {
            out.push(Finding::new(
                "makefile.uncapped-tests",
                file,
                format!(
                    "the \"{name}\" target starts tests without a memory and time cap. Run the step \
                     as `scripts/xtask.sh capped --memory <n>G --time <n>m -- <command>` \
                     (docs/standards/testing.md § Memory and time caps)."
                ),
            ));
            continue;
        };
        let number = |i: usize| {
            caps.get(i)
                .copied()
                .flatten()
                .and_then(|n| n.parse::<u64>().ok())
        };
        let (gib, minutes) = MAX_CAP;
        if number(1).is_none_or(|n| n > u64::from(gib))
            || number(2).is_none_or(|n| n > u64::from(minutes))
        {
            out.push(Finding::new(
                "makefile.over-cap",
                file,
                format!(
                    "the \"{name}\" target's cap is above {gib}G or {minutes}m (MAX_CAP in \
                     crates/bazhen-standards/src/capped.rs), too big to bite."
                ),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAP: &str = "scripts/xtask.sh capped --memory 8G --time 20m --";

    fn rules(name: &str, script: &str, counts: &[&str]) -> Vec<&'static str> {
        let counts = counts.iter().map(|c| (*c).to_owned()).collect();
        failures("Makefile", name, script, &counts)
            .iter()
            .map(|f| f.rule)
            .collect()
    }

    #[test]
    fn passes_a_capped_test_step_a_step_that_starts_none_and_a_counted_target_that_counts() {
        for script in [
            format!("{CAP} vitest run --project unit"),
            format!("pnpm run build:hook && {CAP} vitest run"),
            format!("cd apps/web && ../../{CAP} playwright test"),
            "oxfmt --check".to_owned(),
            "scripts/xtask.sh xtask gate lint".to_owned(),
            "scripts/xtask.sh capped --memory 24G --time 120m -- cargo +nightly fuzz run x"
                .to_owned(),
        ] {
            assert_eq!(rules("t", &script, &[]), Vec::<&str>::new(), "{script}");
        }
        for counting in [
            "scripts/xtask.sh capped --memory 8G --time 120m --memory-kills-counted -- scripts/xtask.sh falsify",
            "scripts/xtask.sh capped --memory 12G --time 115m --memory-kills-counted -- scripts/xtask.sh holder-mutants",
        ] {
            assert_eq!(
                rules("m", counting, &["m"]),
                Vec::<&str>::new(),
                "{counting}"
            );
        }
    }

    #[test]
    fn refuses_each_test_runner_started_without_a_cap() {
        for runner in [
            "vitest run",
            "playwright test",
            "cargo-nextest run",
            "cargo mutants",
            "cargo +nightly fuzz run x",
            "cargo  bench",
            "scripts/xtask.sh xtask gate test",
            "scripts/xtask.sh test-real",
            "scripts/xtask.sh bench-hook",
            "scripts/xtask.sh holder-mutants --group signal",
        ] {
            assert_eq!(
                rules("t", runner, &[]),
                ["makefile.uncapped-tests"],
                "{runner}"
            );
        }
        assert_eq!(
            rules(
                "t",
                "scripts/xtask.sh capped --memory 8G -- vitest run",
                &[]
            ),
            ["makefile.uncapped-tests"]
        );
        assert_eq!(
            rules("t", "vitesting && cargo tests", &[]),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn refuses_a_test_script_joined_but_by_and() {
        for joined in [
            ";", " | tee x", " & wait", "\necho", " || true", " $(echo)", " `echo`",
        ] {
            let script = format!("{CAP} vitest run{joined}");
            assert_eq!(
                rules("t", &script, &[]),
                ["makefile.capped-joins"],
                "{joined:?}"
            );
        }
    }

    #[test]
    fn refuses_a_cap_too_big_to_bite() {
        for (memory, minutes, over) in [(24, 120, false), (25, 120, true), (24, 121, true)] {
            let script = format!(
                "scripts/xtask.sh capped --memory {memory}G --time {minutes}m -- vitest run"
            );
            let want: &[&str] = if over { &["makefile.over-cap"] } else { &[] };
            assert_eq!(rules("t", &script, &[]), want, "{memory}G {minutes}m");
        }
    }

    #[test]
    fn allows_counted_kills_only_where_listed_and_requires_it_there() {
        let counting = format!(
            "scripts/xtask.sh capped --memory 8G --time 20m {COUNTED_KILLS_FLAG} -- vitest run"
        );
        let plain = format!("{CAP} vitest run");
        assert_eq!(rules("t", &counting, &[]), ["makefile.counted-kills"]);
        assert_eq!(rules("t", &counting, &["t"]), Vec::<&str>::new());
        assert_eq!(
            rules("t", &plain, &["t"]),
            ["makefile.counted-kills-missing"]
        );
        assert_eq!(
            rules("t", "echo nothing", &["t"]),
            ["makefile.counted-kills-missing"]
        );
    }
}
