//! CI runs what the checks pass on: a job split into partitions runs every slice of its tests
//! once, and a job that runs a target bounded by capped's `--time` outlasts it, so capped's stop,
//! which says why it stopped, always comes first.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex_automata::meta::Regex;

use crate::finding::Finding;
use crate::make::Target;
use crate::pattern::{found, groups, regex, unbuilt};
use crate::tree::Tree;

/// The targets whose CI job must outlast their capped `--time`, each with why: their caps stop a
/// run with a message saying so, which a job's own timeout would cut off unseen.
pub const OUTLASTS_CAP: [(&str, &str); 2] = [
    (
        "test-falsify",
        "falsify bounds itself, and its log says which tests it judged",
    ),
    (
        "test-falsify-base",
        "the base half bounds itself as the head half does",
    ),
];

/// Minutes a job allows beyond its target's cap: the setup before the step, and a margin.
pub const CAP_MARGIN_MINUTES: u64 = 5;

/// A matrix key whose legs split one run between them, as `--<key>` takes it: `partition`, a
/// slice of the Rust tests (crates/bazhen-xtask/src/gate.rs), or `shard`, a share of falsify's new
/// Rust tests (crates/bazhen-falsify/src/shard.rs).
struct Split {
    key: &'static str,
    /// What its legs name, said in the findings: `partitions` or `shards`.
    family: &'static str,
    /// The findings' rules: a fixed value, and not every slice.
    rules: [&'static str; 2],
    /// The rule for a job that passes `--<key>` with no matrix naming `<key>: <k>/<n>`, if one
    /// does. Shards have none: the e2e shards and the holder's mutants hand `--shard` a number
    /// from a list and its count, which this doesn't read, so only the legs that name
    /// `shard: <k>/<n>`, falsify's, are held.
    no_matrix: Option<&'static str>,
    given: Regex,
    carrier: Regex,
    from_matrix: Regex,
}

impl Split {
    fn new(
        key: &'static str,
        family: &'static str,
        rules: [&'static str; 2],
        no_matrix: Option<&'static str>,
    ) -> Result<Self, String> {
        Ok(Self {
            key,
            family,
            rules,
            no_matrix,
            given: regex(&format!(
                r#"^\s+(?:-\s+)?{key}:\s*["']?(\d+)/(\d+)["']?\s*$"#
            ))?,
            carrier: regex(&format!(
                r"^\s+(\w+):\s*\$\{{\{{\s*matrix\.{key}\s*\}}\}}\s*$"
            ))?,
            from_matrix: regex(&format!(r"\$\{{\{{\s*matrix\.{key}\s*\}}\}}"))?,
        })
    }
}

struct Patterns {
    splits: [Split; 2],
    timeout: Regex,
    matrix_value: Regex,
    cap_time: Regex,
}

static PATTERNS: LazyLock<Result<Patterns, String>> = LazyLock::new(|| {
    Ok(Patterns {
        splits: [
            Split::new(
                "partition",
                "partitions",
                ["partitions.fixed", "partitions.not-every-slice"],
                Some("partitions.no-matrix"),
            )?,
            Split::new(
                "shard",
                "shards",
                ["shards.fixed", "shards.not-every-slice"],
                None,
            )?,
        ],
        timeout: regex(r"^ {4}timeout-minutes:\s*(\d+)\s*$")?,
        matrix_value: regex(r"^\s+(?:-\s+)?[\w-]+:\s*([a-z][a-z0-9-]*)\s*$")?,
        cap_time: regex(r"scripts/xtask\.sh capped --memory \d+G --time (\d+)m")?,
    })
});

/// A workflow's jobs, by name: each `jobs:` entry's lines, up to the next.
pub fn jobs(text: &str) -> BTreeMap<String, Vec<&str>> {
    let mut out: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut in_jobs = false;
    let mut current: Option<String> = None;
    for line in text.split('\n') {
        if line
            .chars()
            .next()
            .is_some_and(|c| !c.is_whitespace() && c != '#')
        {
            in_jobs = line.trim_end() == "jobs:";
            current = None;
            continue;
        }
        let job = in_jobs
            .then(|| line.strip_prefix("  "))
            .flatten()
            .and_then(|rest| rest.trim_end().strip_suffix(':'))
            .filter(|name| {
                !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            });
        if let Some(name) = job {
            out.insert(name.to_owned(), Vec::new());
            current = Some(name.to_owned());
        } else if let Some(lines) = current.as_ref().and_then(|name| out.get_mut(name)) {
            lines.push(line);
        }
    }
    out
}

/// Whether `line` names `$name` or `${name}` as a word.
fn names_variable(line: &str, name: &str) -> bool {
    [format!("${name}"), format!("${{{name}")]
        .iter()
        .any(|var| {
            line.match_indices(var.as_str()).any(|(at, _)| {
                line.get(at + var.len()..)
                    .and_then(|rest| rest.chars().next())
                    .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
            })
        })
}

/// Why a job's legs would not run each of its test partitions, or falsify's shards, once. A job
/// whose matrix names `partition: <k>/<n>` hands each leg's to `--partition`, which runs that slice
/// alone, so between them its legs must name each of 1..n for one n, once: a leg left out drops
/// its slice of the tests, with every check still green. `shard: <k>/<n>` and `--shard` likewise.
fn split_failures(split: &Split, file: &str, job: &str, lines: &[&str]) -> Vec<Finding> {
    let (key, family) = (split.key, split.family);
    let [fixed, not_every_slice] = split.rules;
    let flag = format!("--{key}");
    let mut out = Vec::new();
    let given: Vec<(u64, u64)> = lines
        .iter()
        .filter_map(|line| groups(&split.given, line))
        .filter_map(|caps| {
            let number = |i: usize| caps.get(i).copied().flatten()?.parse().ok();
            Some((number(1)?, number(2)?))
        })
        .collect();
    let code: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect();
    let passing: Vec<&str> = code.iter().copied().filter(|l| l.contains(&flag)).collect();
    if given.is_empty() {
        if let Some(no_matrix) = split.no_matrix
            && !passing.is_empty()
        {
            out.push(Finding::new(
                no_matrix,
                file,
                format!(
                    "job {job} passes {flag} but its matrix names no `{key}: <k>/<n>`, so nothing \
                     shows its legs run every {key}."
                ),
            ));
        }
        return out;
    }
    // The variables the job sets to the leg's value, which a step may pass as `$NAME`.
    let carriers: Vec<&str> = code
        .iter()
        .filter_map(|line| groups(&split.carrier, line)?.get(1).copied().flatten())
        .collect();
    for line in passing {
        if !found(&split.from_matrix, line)
            && !carriers.iter().any(|name| names_variable(line, name))
        {
            out.push(Finding::new(
                fixed,
                file,
                format!(
                    "job {job} passes {flag} other than its leg's `matrix.{key}`: `{}`, so every \
                     leg could run one {key}.",
                    line.trim()
                ),
            ));
        }
    }
    let counts: BTreeSet<u64> = given.iter().map(|(_, n)| *n).collect();
    let mut indexes: Vec<u64> = given.iter().map(|(k, _)| *k).collect();
    indexes.sort_unstable();
    let whole: Vec<u64> = (1..=counts.first().copied().unwrap_or(0)).collect();
    if counts.len() != 1 || indexes != whole {
        let named: Vec<String> = given.iter().map(|(k, n)| format!("{k}/{n}")).collect();
        out.push(Finding::new(
            not_every_slice,
            file,
            format!(
                "job {job}'s legs name the {family} {}: they must be 1/n to n/n for one n, each \
                 once, or a share of the tests runs nowhere.",
                named.join(", ")
            ),
        ));
    }
    out
}

/// The longest `--time` of the capped steps a target's own command runs, in minutes.
fn cap_minutes(p: &Patterns, target: &Target) -> Option<u64> {
    let command = target.command.as_deref()?;
    command
        .split("&&")
        .filter_map(|step| {
            groups(&p.cap_time, step)?
                .get(1)
                .copied()
                .flatten()?
                .parse()
                .ok()
        })
        .max()
}

/// Why a job that runs a target `OUTLASTS_CAP` lists would stop before the target's cap does:
/// its `timeout-minutes` must exceed the cap by `CAP_MARGIN_MINUTES`. A job runs a target when a
/// step's `make` names it, or when its matrix names it and a step runs `make` on a variable.
fn cap_timeout_failures(
    p: &Patterns,
    file: &str,
    job: &str,
    lines: &[&str],
    targets: &BTreeMap<String, Target>,
) -> Vec<Finding> {
    let runs_variable = lines.iter().any(|line| {
        line.split("make ")
            .skip(1)
            .any(|rest| rest.trim_start_matches('"').starts_with('$'))
    });
    let named = |target: &str| {
        lines.iter().any(|line| {
            line.split("make ")
                .skip(1)
                .any(|rest| rest.split_whitespace().next() == Some(target))
        }) || (runs_variable
            && lines.iter().any(|line| {
                groups(&p.matrix_value, line)
                    .and_then(|caps| caps.get(1).copied().flatten())
                    .is_some_and(|value| value == target)
            }))
    };
    let timeout: Option<u64> = lines.iter().find_map(|line| {
        groups(&p.timeout, line)?
            .get(1)
            .copied()
            .flatten()?
            .parse()
            .ok()
    });
    let mut out = Vec::new();
    for (target, _) in OUTLASTS_CAP.iter().filter(|(t, _)| named(t)) {
        let Some(cap) = targets.get(*target).and_then(|t| cap_minutes(p, t)) else {
            out.push(Finding::new(
                "workflows.cap-timeout",
                file,
                format!(
                    "job {job} runs `make {target}`, which OUTLASTS_CAP in \
                     crates/bazhen-standards/src/workflows.rs lists, but its command runs no \
                     capped step with a --time."
                ),
            ));
            continue;
        };
        let least = cap + CAP_MARGIN_MINUTES;
        if timeout.is_none_or(|minutes| minutes < least) {
            out.push(Finding::new(
                "workflows.cap-timeout",
                file,
                format!(
                    "job {job} runs `make {target}` under capped --time {cap}m, so its \
                     timeout-minutes must be at least {least}: a job stopped first cuts off \
                     capped's message saying why the run stopped."
                ),
            ));
        }
    }
    out
}

/// Why a workflow job would skip a slice of its tests, or stop before its target's cap.
pub fn failures(tree: &dyn Tree, targets: &BTreeMap<String, Target>) -> Vec<Finding> {
    let p = match &*PATTERNS {
        Ok(p) => p,
        Err(why) => return vec![unbuilt("workflows", why)],
    };
    let mut out = Vec::new();
    for file in tree.paths().iter().filter(|f| {
        f.strip_prefix(".github/workflows/").is_some_and(|name| {
            !name.contains('/')
                && std::path::Path::new(name).extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("yml") || ext.eq_ignore_ascii_case("yaml")
                })
        })
    }) {
        let Ok(Ok(text)) = tree.read(file).map(String::from_utf8) else {
            out.push(Finding::new(
                "workflows.unreadable",
                file,
                "can't be read as UTF-8 text.",
            ));
            continue;
        };
        for (job, lines) in jobs(&text) {
            for split in &p.splits {
                out.extend(split_failures(split, file, &job, &lines));
            }
            out.extend(cap_timeout_failures(p, file, &job, &lines, targets));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    /// A job named `j` whose matrix gives each of `legs` as its partition, and whose step is
    /// `step`.
    fn job(legs: &[&str], step: &str) -> String {
        let mut text = String::from("name: CI\non: push\njobs:\n  j:\n    timeout-minutes: 30\n");
        if !legs.is_empty() {
            text.push_str("    strategy:\n      matrix:\n        include:\n");
            let legs: String = legs
                .iter()
                .flat_map(|leg| ["          - os: x\n            partition: ", leg, "\n"])
                .collect();
            text.push_str(&legs);
        }
        text + &format!(
            "    steps:\n      - env:\n          P: ${{{{ matrix.partition }}}}\n        run: {step}\n"
        )
    }

    /// The rules `text`, as ci.yml, breaks, given the Makefile's `targets`.
    fn rules_with(text: &str, targets: &BTreeMap<String, Target>) -> Vec<&'static str> {
        let tree: MemTree = [(".github/workflows/ci.yml", text)].into_iter().collect();
        failures(&tree, targets).iter().map(|f| f.rule).collect()
    }

    fn rules(text: &str) -> Vec<&'static str> {
        rules_with(text, &BTreeMap::new())
    }

    const RUN: &str = r#"make test-rust-all ARGS="--partition $P""#;

    #[test]
    fn reads_each_job_up_to_the_next_and_nothing_outside_jobs() {
        let text = "on:\n  push:\njobs:\n  a:\n    x: 1\n  # a comment\n\n  b-2:\n    y: 2\nenv:\n  c:\n    z: 3\n";
        let read = jobs(text);
        assert_eq!(read.keys().collect::<Vec<_>>(), ["a", "b-2"]);
        assert_eq!(read["a"], ["    x: 1", "  # a comment", ""]);
        assert_eq!(read["b-2"], ["    y: 2"]);
    }

    #[test]
    fn passes_legs_that_name_each_partition_once_in_any_order() {
        assert_eq!(rules(&job(&["1/2", "2/2"], RUN)), Vec::<&str>::new());
        assert_eq!(
            rules(&job(&["3/3", "\"1/3\"", "'2/3'"], RUN)),
            Vec::<&str>::new()
        );
        let direct = r#"make test-rust-all ARGS="--partition ${{ matrix.partition }}""#;
        assert_eq!(rules(&job(&["1/1"], direct)), Vec::<&str>::new());
        assert_eq!(
            rules(&job(&["1/2", "2/2"], r#"x --partition "${P}""#)),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn holds_falsify_s_shards_to_every_share_once_as_it_holds_partitions() {
        // Each leg a falsify half, its shard handed to `--shard` through a variable.
        let shards = |legs: &[&str], step: &str| {
            let legs: String = legs
                .iter()
                .flat_map(|leg| ["          - half: head\n            shard: ", leg, "\n"])
                .collect();
            format!(
                "name: CI\non: push\njobs:\n  f:\n    timeout-minutes: 30\n    strategy:\n      \
                 matrix:\n        include:\n{legs}    steps:\n      - env:\n          S: \
                 ${{{{ matrix.shard }}}}\n        run: {step}\n"
            )
        };
        let run = r#"x --base main --shard "$S""#;
        assert_eq!(
            rules(&shards(&["1/3", "2/3", "3/3"], run)),
            Vec::<&str>::new()
        );
        assert_eq!(
            rules(&shards(&["1/3", "3/3"], run)),
            ["shards.not-every-slice"]
        );
        assert_eq!(
            rules(&shards(&["1/2", "2/2"], "x --shard 1/2")),
            ["shards.fixed"]
        );
        // A `--shard` with no `shard: <k>/<n>` legs is another job's, which this doesn't hold.
        assert_eq!(rules(&job(&[], "x --shard 1/2")), Vec::<&str>::new());
    }

    #[test]
    fn flags_legs_that_leave_a_partition_out_repeat_one_or_mix_counts() {
        for legs in [
            &["1/3", "2/3"][..],
            &["1/2", "1/2", "2/2"],
            &["1/2", "2/3"],
            &["0/1", "1/1"],
            &["2/2"],
        ] {
            assert_eq!(
                rules(&job(legs, RUN)),
                ["partitions.not-every-slice"],
                "{legs:?}"
            );
        }
    }

    #[test]
    fn flags_a_partition_passed_without_the_legs_own() {
        assert_eq!(rules(&job(&[], RUN)), ["partitions.no-matrix"]);
        assert_eq!(
            rules(&job(&["1/2", "2/2"], "x --partition 1/2")),
            ["partitions.fixed"]
        );
        // A variable that only starts with the carrier's name isn't it.
        assert_eq!(
            rules(&job(&["1/2", "2/2"], "x --partition $PX")),
            ["partitions.fixed"]
        );
        // A comment passes nothing.
        let commented = job(&[], "true\n        # x --partition 1/2");
        assert_eq!(rules(&commented), Vec::<&str>::new());
    }

    /// A target whose command runs under capped for `minutes`, or runs no cap at all.
    fn targets(name: &str, minutes: Option<u64>) -> BTreeMap<String, Target> {
        let command = minutes.map_or_else(
            || "exec node scripts/x.ts".to_owned(),
            |m| format!("exec scripts/xtask.sh capped --memory 8G --time {m}m -- x"),
        );
        let target = Target {
            line: 1,
            doc: Some("x".into()),
            deps: Vec::new(),
            parallel: false,
            command: Some(command),
        };
        [(name.to_owned(), target)].into()
    }

    /// A job allowing `timeout` minutes, if any, that runs `make test-falsify` as `run`.
    fn falsify_job(timeout: Option<u64>, run: &str) -> String {
        let timeout = timeout.map_or(String::new(), |t| format!("    timeout-minutes: {t}\n"));
        format!(
            "jobs:\n  f:\n{timeout}    strategy:\n      matrix:\n        include:\n          - task: test-falsify\n    steps:\n      - run: {run}\n"
        )
    }

    #[test]
    fn requires_a_falsify_job_to_outlast_its_targets_cap_by_the_margin() {
        let capped = targets("test-falsify", Some(120));
        let at = |timeout, run| rules_with(&falsify_job(timeout, run), &capped);
        assert_eq!(at(Some(125), "make test-falsify"), Vec::<&str>::new());
        assert_eq!(
            at(Some(124), "make test-falsify"),
            ["workflows.cap-timeout"]
        );
        assert_eq!(at(None, "make test-falsify"), ["workflows.cap-timeout"]);
        // A step that runs make on a variable runs each target its matrix names.
        assert_eq!(
            at(Some(124), r#"make "$TASK" ARGS=x"#),
            ["workflows.cap-timeout"]
        );
        assert_eq!(at(Some(125), "make $TASK"), Vec::<&str>::new());
        // A matrix that names the target runs nothing when no step runs make on a variable.
        assert_eq!(at(Some(30), "make check"), Vec::<&str>::new());
    }

    #[test]
    fn reads_the_longest_cap_a_target_runs_and_flags_one_that_runs_none() {
        let mut two = targets("test-falsify", Some(120));
        if let Some(t) = two.get_mut("test-falsify") {
            t.command = Some(
                "exec scripts/xtask.sh capped --memory 4G --time 10m -- a && scripts/xtask.sh capped --memory 4G --time 200m -- b"
                    .into(),
            );
        }
        assert_eq!(
            rules_with(&falsify_job(Some(125), "make test-falsify"), &two),
            ["workflows.cap-timeout"]
        );
        let uncapped = targets("test-falsify", None);
        assert_eq!(
            rules_with(&falsify_job(Some(500), "make test-falsify"), &uncapped),
            ["workflows.cap-timeout"]
        );
    }

    #[test]
    fn reads_only_the_workflows_github_runs() {
        let bad = job(&["1/2"], RUN);
        let tree: MemTree = [
            (".github/workflows/a.yml", bad.as_bytes()),
            (".github/workflows/b.YAML", bad.as_bytes()),
            (".github/workflows/old/c.yml", bad.as_bytes()),
            (".github/actions/d.yml", bad.as_bytes()),
            (".github/workflows/e.yml", b"\xff".as_slice()),
        ]
        .into_iter()
        .collect();
        let found: Vec<(String, &str)> = failures(&tree, &BTreeMap::new())
            .into_iter()
            .map(|f| (f.file, f.rule))
            .collect();
        assert_eq!(
            found,
            [
                (
                    ".github/workflows/a.yml".into(),
                    "partitions.not-every-slice"
                ),
                (
                    ".github/workflows/b.YAML".into(),
                    "partitions.not-every-slice"
                ),
                (".github/workflows/e.yml".into(), "workflows.unreadable"),
            ]
        );
    }
}
