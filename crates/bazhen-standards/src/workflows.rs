//! CI runs what the checks pass on: a job split into partitions runs every slice of its tests
//! once, a job whose matrix lists its shards runs every share of the count it passes once,
//! falsify's shards each leave a ledger that a job needing them gathers, and a job that runs
//! a target bounded by capped's `--time` outlasts it, so capped's stop, which says why it
//! stopped, always comes first.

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
    /// does. Shards have none: the e2e and gallery shards and the holder's mutants hand `--shard`
    /// a number from a list and the count in the step, which `listed_shard_failures` holds.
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
    half: Regex,
    needs: Regex,
    timeout: Regex,
    matrix_value: Regex,
    cap_time: Regex,
    shard_flow: Regex,
    shard_item: Regex,
    shard_one: Regex,
    shard_passed: Regex,
    shard_carrier: Regex,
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
        half: regex(r"^\s+(?:-\s+)?half:\s*([a-z]+)")?,
        needs: regex(r"^ {4}needs:\s*(.*)$")?,
        timeout: regex(r"^ {4}timeout-minutes:\s*(\d+)\s*$")?,
        matrix_value: regex(r"^\s+(?:-\s+)?[\w-]+:\s*([a-z][a-z0-9-]*)\s*$")?,
        cap_time: regex(r"scripts/xtask\.sh capped --memory \d+G --time (\d+)m")?,
        shard_flow: regex(r"^\s+shard:\s*\[([^\]]*)\]\s*$")?,
        shard_item: regex(r#"^\s+-\s+["']?(\d+)["']?\s*$"#)?,
        shard_one: regex(r#"^\s+(?:-\s+)?shard:\s*["']?(\d+)["']?\s*$"#)?,
        shard_passed: regex(
            r#"^--shard[\s=]+["']?(\$\{\{\s*matrix\.shard\s*\}\}|\$\{\w+\}|\$\w+)/(\d+)(?:[^\w/]|$)"#,
        )?,
        shard_carrier: regex(r#"^\s+(\w+):\s*["']?\$\{\{\s*matrix\.shard\s*\}\}["']?\s*$"#)?,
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

/// Each leg's `<key>: <k>/<n>`, by the first word of the leg's `half:`, or by "" for a leg that
/// names none.
fn slices_by_half<'a>(
    split: &Split,
    half_of: &Regex,
    lines: &[&'a str],
) -> BTreeMap<&'a str, Vec<(u64, u64)>> {
    let mut out: BTreeMap<&str, Vec<(u64, u64)>> = BTreeMap::new();
    let mut half = "";
    for line in lines {
        if line.trim_start().starts_with("- ") {
            half = "";
        }
        if let Some(word) = groups(half_of, line).and_then(|caps| caps.get(1).copied().flatten()) {
            half = word;
        }
        let Some(caps) = groups(&split.given, line) else {
            continue;
        };
        let number = |i: usize| caps.get(i).copied().flatten()?.parse().ok();
        if let (Some(k), Some(n)) = (number(1), number(2)) {
            out.entry(half).or_default().push((k, n));
        }
    }
    out
}

/// Why a job's legs would not run each of its test partitions, or falsify's shards, once. A job
/// whose matrix names `partition: <k>/<n>` hands each leg's to `--partition`, which runs that slice
/// alone, so between them its legs must name each of 1..n for one n, once: a leg left out drops
/// its slice of the tests, with every check still green. `shard: <k>/<n>` and `--shard` likewise,
/// for each falsify half the legs name apart: each half shards the tests of its own.
fn split_failures(
    split: &Split,
    half_of: &Regex,
    file: &str,
    job: &str,
    lines: &[&str],
) -> Vec<Finding> {
    let (key, family) = (split.key, split.family);
    let [fixed, not_every_slice] = split.rules;
    let flag = format!("--{key}");
    let mut out = Vec::new();
    let by_half = slices_by_half(split, half_of, lines);
    let code: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect();
    let passing: Vec<&str> = code.iter().copied().filter(|l| l.contains(&flag)).collect();
    if by_half.is_empty() {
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
    for (half, given) in &by_half {
        let counts: BTreeSet<u64> = given.iter().map(|(_, n)| *n).collect();
        let mut indexes: Vec<u64> = given.iter().map(|(k, _)| *k).collect();
        indexes.sort_unstable();
        let whole: Vec<u64> = (1..=counts.first().copied().unwrap_or(0)).collect();
        if counts.len() != 1 || indexes != whole {
            let named: Vec<String> = given.iter().map(|(k, n)| format!("{k}/{n}")).collect();
            let legs = if half.is_empty() {
                "legs".to_owned()
            } else {
                format!("{half} legs")
            };
            out.push(Finding::new(
                not_every_slice,
                file,
                format!(
                    "job {job}'s {legs} name the {family} {}: they must be 1/n to n/n for one n, \
                     each once, or a share of the tests runs nowhere.",
                    named.join(", ")
                ),
            ));
        }
    }
    out
}

/// `line` without a YAML comment: nothing for a line that is one, and up to a ` #` that starts
/// one otherwise.
fn uncommented(line: &str) -> &str {
    if line.trim_start().starts_with('#') {
        return "";
    }
    line.find(" #")
        .or_else(|| line.find("\t#"))
        .map_or(line, |at| line.get(..at).unwrap_or(line))
}

/// The shards a job's `matrix:` lists as numbers, a number for each leg GitHub runs: the list
/// after `shard:` or under it, a leg `include:` adds with a shard the list lacks (one with a shard
/// it has only adds keys to that leg), less each shard an `exclude:` names. Comments and blank
/// lines are skipped; nothing outside `matrix:` is read.
fn listed_shards(p: &Patterns, lines: &[&str]) -> Vec<u64> {
    let (mut listed, mut included, mut excluded) = (Vec::new(), Vec::new(), Vec::new());
    let mut matrix: Option<usize> = None;
    let mut child: Option<usize> = None;
    let mut section = "";
    for raw in lines.iter().copied() {
        let line = uncommented(raw).trim_end();
        if line.trim().is_empty() {
            continue;
        }
        let at = indent(line);
        let number = |re: &Regex| -> Option<u64> {
            groups(re, line)?.get(1).copied().flatten()?.parse().ok()
        };
        if matrix.is_some_and(|m| at <= m) {
            matrix = None;
        }
        let Some(_) = matrix else {
            if line.trim() == "matrix:" {
                (matrix, child) = (Some(at), None);
                section = "";
            }
            continue;
        };
        let child = *child.get_or_insert(at);
        let trimmed = line.trim_start();
        if section == "shard" && trimmed.starts_with("- ") {
            listed.extend(number(&p.shard_item));
            continue;
        }
        let in_legs = trimmed.starts_with("- ") && matches!(section, "include" | "exclude");
        if at <= child && !in_legs {
            section = trimmed
                .trim_start_matches("- ")
                .split(':')
                .next()
                .unwrap_or_default()
                .trim();
            if let Some(list) =
                groups(&p.shard_flow, line).and_then(|caps| caps.get(1).copied().flatten())
            {
                listed.extend(list.split(',').filter_map(|value| {
                    value.trim().trim_matches(['"', '\'']).parse::<u64>().ok()
                }));
            }
        } else if section == "include" {
            included.extend(number(&p.shard_one));
        } else if section == "exclude" {
            excluded.extend(number(&p.shard_one));
        }
    }
    let base = listed.clone();
    listed.extend(included.into_iter().filter(|n| !base.contains(n)));
    listed.retain(|n| !excluded.contains(n));
    listed
}

/// Each `--shard` passed on `line`, as a flag: from the start, a space, a quote or `=` before it,
/// and a space or `=` after it.
fn shard_flags(line: &str) -> impl Iterator<Item = &str> {
    line.match_indices("--shard").filter_map(|(at, flag)| {
        let before = line.get(..at)?.chars().next_back();
        let after = line.get(at + flag.len()..)?.chars().next();
        let flagged = before.is_none_or(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '='))
            && after.is_some_and(|c| c.is_whitespace() || c == '=');
        flagged.then(|| line.get(at..)).flatten()
    })
}

/// Whether the sorted `listed` is each share of `count` once: 1 to n, or 0 to n - 1.
fn every_share(listed: &[u64], count: u64) -> bool {
    let from = |first: u64| {
        listed
            .iter()
            .zip(first..)
            .all(|(shard, want)| *shard == want)
    };
    u64::try_from(listed.len()).is_ok_and(|legs| legs == count) && (from(1) || from(0))
}

/// Why a job whose matrix lists its shards as numbers would not run every share once. Each leg
/// hands `--shard` its own number over the count, written in the step (`--shard $SHARD/2`), so the
/// list must be each share of that count once: 1 to n, as Playwright counts them, or 0 to n - 1, as
/// cargo-mutants does. A share left out runs nowhere with every leg green; a number of the wrong
/// base the tool refuses, which fails the run. A job that passes its leg's shard over a count but
/// whose list this can't read fails too, so a form it doesn't know can't let a share go.
fn listed_shard_failures(p: &Patterns, file: &str, job: &str, lines: &[&str]) -> Vec<Finding> {
    let mut listed = listed_shards(p, lines);
    listed.sort_unstable();
    let carriers: Vec<&str> = lines
        .iter()
        .filter_map(|line| groups(&p.shard_carrier, line)?.get(1).copied().flatten())
        .collect();
    let mut fixed = Vec::new();
    let mut counts = BTreeSet::new();
    for line in lines.iter().map(|line| uncommented(line)) {
        for flag in shard_flags(line) {
            let passed = groups(&p.shard_passed, flag).and_then(|caps| {
                let value = caps.get(1).copied().flatten()?;
                let count: u64 = caps.get(2).copied().flatten()?.parse().ok()?;
                let name = value
                    .trim_start_matches('$')
                    .trim_start_matches('{')
                    .trim_end_matches('}');
                (value.contains("matrix.shard") || carriers.contains(&name)).then_some(count)
            });
            match passed {
                Some(count) => {
                    counts.insert(count);
                }
                None => fixed.push(line.trim()),
            }
        }
    }
    if listed.is_empty() {
        return counts
            .first()
            .map(|count| {
                Finding::new(
                    "shards.list-unread",
                    file,
                    format!(
                        "job {job} passes its leg's --shard over {count}, but its matrix lists no \
                         shards this reads as numbers (`shard: [1, 2]`, a list under `shard:`, or \
                         `include:` legs), so nothing shows its legs run every share."
                    ),
                )
            })
            .into_iter()
            .collect();
    }
    let mut out: Vec<Finding> = fixed
        .into_iter()
        .map(|line| {
            Finding::new(
                "shards.list-fixed",
                file,
                format!(
                    "job {job} lists its shards but passes --shard other than its leg's over a \
                     count: `{line}`, so every leg could run one share."
                ),
            )
        })
        .collect();
    for count in counts {
        if !every_share(&listed, count) {
            let named: Vec<String> = listed.iter().map(u64::to_string).collect();
            out.push(Finding::new(
                "shards.list-not-every-slice",
                file,
                format!(
                    "job {job}'s legs list the shards {} and pass --shard over {count}: they must \
                     be 1 to {count}, or 0 to {}, each once, or a share of the tests runs nowhere.",
                    named.join(", "),
                    count.saturating_sub(1)
                ),
            ));
        }
    }
    out
}

/// The halves of a job's falsify shards: the first word of the `half:` of each leg that names a
/// `shard: <k>/<n>`, or none when no leg does.
fn sharded_halves(p: &Patterns, shard: &Split, lines: &[&str]) -> BTreeSet<String> {
    let mut halves = BTreeSet::new();
    let mut half: Option<&str> = None;
    for line in lines {
        if line.trim_start().starts_with("- ") {
            half = None;
        }
        if let Some(word) = groups(&p.half, line).and_then(|caps| caps.get(1).copied().flatten()) {
            half = Some(word);
        }
        if found(&shard.given, line) {
            halves.insert(half.unwrap_or("head").to_owned());
        }
    }
    halves
}

/// The jobs `lines` needs: a `needs:` line's names, or the list under it.
fn needs<'a>(p: &Patterns, lines: &[&'a str]) -> BTreeSet<&'a str> {
    let mut out = BTreeSet::new();
    let mut listed = false;
    for line in lines {
        if let Some(inline) = groups(&p.needs, line).and_then(|caps| caps.get(1).copied().flatten())
        {
            out.extend(
                inline
                    .split(|c: char| c == '[' || c == ']' || c == ',' || c.is_whitespace())
                    .filter(|word| !word.is_empty()),
            );
            listed = inline.trim().is_empty();
        } else if listed && let Some(item) = line.trim_start().strip_prefix("- ") {
            out.insert(item.trim());
        } else {
            listed = false;
        }
    }
    out
}

/// The job whose result is the required `falsify` check.
const REQUIRED_GATE: &str = "falsify";

/// Why falsify's shards could pass without anyone comparing them. Each shard computes from its
/// own listings which shard judges each new test, so the step of a leg that names `shard: <k>/<n>`
/// must pass `--ledger` beside `--shard`, for each leg to leave its account. And the required
/// check must run `falsify gather <half>` for each half sharded, in a way that can't pass without
/// it: gather fails unless the ledgers agree (crates/bazhen-falsify/src/ledger.rs). That each
/// shard runs once is held by `shards.fixed` and `shards.not-every-slice`, not by gather.
fn gather_failures(p: &Patterns, file: &str, jobs: &BTreeMap<String, Vec<&str>>) -> Vec<Finding> {
    let Some(shard) = p.splits.iter().find(|s| s.key == "shard") else {
        return Vec::new();
    };
    let code: BTreeMap<&str, Vec<String>> = jobs
        .iter()
        .map(|(job, lines)| {
            let code = lines
                .iter()
                .filter(|line| !line.trim_start().starts_with('#'))
                .map(|line| (*line).to_owned())
                .collect();
            (job.as_str(), code)
        })
        .collect();
    let none = Vec::new();
    let code_of = |job: &str| code.get(job).unwrap_or(&none);
    let mut out = Vec::new();
    for (job, lines) in jobs {
        let halves = sharded_halves(p, shard, lines);
        if halves.is_empty() {
            continue;
        }
        let legs = code_of(job);
        let ledgered = |lines: &[String]| lines.iter().any(|line| line.contains("--ledger"));
        let shard_steps: Vec<&[String]> = legs
            .iter()
            .enumerate()
            .filter(|(_, line)| line.contains("--shard"))
            .map(|(at, _)| step_of(legs, at))
            .collect();
        let unledgered = if shard_steps.is_empty() {
            !ledgered(legs)
        } else {
            shard_steps.iter().any(|step| !ledgered(step))
        };
        if unledgered {
            out.push(Finding::new(
                "shards.no-ledger",
                file,
                format!(
                    "job {job}'s legs are falsify's shards but a step that passes --shard passes \
                     no --ledger, so that shard leaves no account for gather to compare."
                ),
            ));
        }
        for half in &halves {
            let faults: Vec<Option<String>> = jobs
                .iter()
                .filter(|(_, other)| needs(p, other).contains(job.as_str()))
                .flat_map(|(by, _)| {
                    let lines = code_of(by);
                    lines
                        .iter()
                        .enumerate()
                        .filter(|(_, line)| gathers(line, half))
                        .map(move |(at, _)| gather_fault(by, lines, at))
                })
                .collect();
            if faults.is_empty() {
                out.push(Finding::new(
                    "shards.not-gathered",
                    file,
                    format!(
                        "no job that needs {job} runs `falsify gather {half}`, so nothing checks \
                         that the {half} shards left one ledger each and all assigned the new \
                         tests alike."
                    ),
                ));
            } else if let Some(fault) = faults
                .iter()
                .all(Option::is_some)
                .then(|| faults.iter().flatten().next())
                .flatten()
            {
                out.push(Finding::new(
                    "shards.gather-skippable",
                    file,
                    format!(
                        "`falsify gather {half}` can pass the required check without running: \
                         {fault}"
                    ),
                ));
            }
        }
    }
    out
}

/// Whether `line` runs falsify's gather of `half`: falsify's binary, by its path, then
/// `gather <half>`.
fn gathers(line: &str, half: &str) -> bool {
    let line = line.trim_start().trim_start_matches("- ");
    let line = line.strip_prefix("run:").unwrap_or(line);
    let words: Vec<&str> = line.split_whitespace().collect();
    matches!(
        words.as_slice(),
        [binary, "gather", h, ..]
            if (*binary == "falsify" || binary.ends_with("/falsify")) && *h == half
    )
}

/// The job-level `if:`s the required job must have one of: it runs whatever became of the
/// shards, but for a cancelled run, and only on pull requests. Any other, or none, which is
/// `success()`, can skip it, and a skipped required check counts as passed.
const GATE_IFS: [&str; 2] = [
    "if: ${{ !cancelled() }}",
    "if: ${{ !cancelled() && github.event_name == 'pull_request' }}",
];

/// Why the gather at `lines[at]`, of job `by`, can pass the required check without failing it
/// when the ledgers disagree, if it can.
fn gather_fault(by: &str, lines: &[String], at: usize) -> Option<String> {
    let key = |line: &str| line.trim_start().trim_start_matches("- ").to_owned();
    if by != REQUIRED_GATE {
        return Some(format!(
            "job {by} runs it, not the {REQUIRED_GATE} job, whose result is the required check."
        ));
    }
    if !lines
        .iter()
        .any(|line| indent(line) == 4 && key(line).starts_with("if:"))
    {
        return Some(format!(
            "job {by} has no if:, so a failing shard skips it under the default success(), and a \
             skipped required check passes."
        ));
    }
    if let Some(guard) = lines
        .iter()
        .find(|line| indent(line) == 4 && key(line).starts_with("if:"))
        .filter(|line| !GATE_IFS.contains(&line.trim()))
    {
        return Some(format!(
            "job {by}'s `{}` can skip it, and a skipped required check passes.",
            guard.trim()
        ));
    }
    if lines
        .iter()
        .any(|line| key(line).starts_with("continue-on-error:"))
    {
        return Some(format!("job {by} sets continue-on-error."));
    }
    let step = step_of(lines, at);
    let own = step.first().map_or(0, |line| indent(line)) + 2;
    let guarded = step
        .iter()
        .enumerate()
        .any(|(i, line)| (i == 0 || indent(line) == own) && key(line).starts_with("if:"));
    if guarded {
        return Some(format!("its step in job {by} has an if: of its own."));
    }
    let line = lines.get(at).map_or("", String::as_str);
    let after = line.split_once(" gather ").map_or("", |(_, rest)| rest);
    if ["||", ";", "&", "|"].iter().any(|op| after.contains(op)) {
        return Some(format!(
            "its command in job {by} goes on past it: `{}`.",
            line.trim()
        ));
    }
    None
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The lines of the step that holds `lines[at]`: from its `- ` to the next line no deeper.
fn step_of(lines: &[String], at: usize) -> &[String] {
    let here = lines.get(at).map_or(0, |line| indent(line));
    let start = lines
        .iter()
        .enumerate()
        .take(at + 1)
        .rev()
        .find(|(i, line)| line.trim_start().starts_with("- ") && (*i == at || indent(line) < here))
        .map_or(at, |(i, _)| i);
    let top = lines.get(start).map_or(0, |line| indent(line));
    let end = lines
        .iter()
        .enumerate()
        .skip(start + 1)
        .find(|(_, line)| !line.trim().is_empty() && indent(line) <= top)
        .map_or(lines.len(), |(i, _)| i);
    lines.get(start..end).unwrap_or_default()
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
        let jobs = jobs(&text);
        for (job, lines) in &jobs {
            for split in &p.splits {
                out.extend(split_failures(split, &p.half, file, job, lines));
            }
            out.extend(listed_shard_failures(p, file, job, lines));
            out.extend(cap_timeout_failures(p, file, job, lines, targets));
        }
        out.extend(gather_failures(p, file, &jobs));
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

    /// A job `f` whose legs are the `half` half's shards `legs`, its step `step`, and a job `g`
    /// that needs it and gathers that half.
    fn sharded(legs: &[&str], step: &str, half: &str) -> String {
        let legs: String = legs
            .iter()
            .flat_map(|leg| {
                [
                    "          - half: ",
                    half,
                    " x\n            shard: ",
                    leg,
                    "\n",
                ]
            })
            .collect();
        format!(
            "name: CI\non: push\njobs:\n  f:\n    timeout-minutes: 30\n    strategy:\n      \
             matrix:\n        include:\n{legs}          - half: base\n    steps:\n      - env:\n          \
             S: ${{{{ matrix.shard }}}}\n        run: {step}\n  falsify:\n    if: ${{{{ !cancelled() }}}}\n    \
             needs: f\n    steps:\n      \
             - run: l/falsify gather {half} l\n"
        )
    }

    #[test]
    fn holds_falsify_s_shards_to_a_ledger_each_gathered_by_a_job_needing_them() {
        let run = r#"x --shard "$S" --ledger d"#;
        assert_eq!(
            rules(&sharded(&["1/2", "2/2"], run, "head")),
            Vec::<&str>::new()
        );
        assert_eq!(
            rules(&sharded(&["1/2", "2/2"], r#"x --shard "$S""#, "head")),
            ["shards.no-ledger"]
        );
        let ungathered = |text: String, from: &str, to: &str| {
            assert!(text.contains(from));
            rules(&text.replace(from, to))
        };
        let text = || sharded(&["1/2", "2/2"], run, "head");
        // Gathering another half, a gather in a comment, or in a job that doesn't need the shards.
        for (from, to) in [
            ("gather head", "gather base"),
            ("- run: l/falsify gather", "# - run: l/falsify gather"),
            ("needs: f", "needs: e"),
        ] {
            assert_eq!(
                ungathered(text(), from, to),
                ["shards.not-gathered"],
                "{to}"
            );
        }
        // A step that passes --shard with no --ledger, though another step passes one.
        assert_eq!(
            rules(&sharded(
                &["1/2", "2/2"],
                "x --shard \"$S\"\n      - run: y --ledger d",
                "head"
            )),
            ["shards.no-ledger"]
        );
        // A line that names gather but doesn't run falsify's.
        assert_eq!(
            ungathered(text(), "- run: l/falsify gather", "- run: echo gather"),
            ["shards.not-gathered"]
        );
        // `needs:` as a list, inline or under it.
        for needs in ["needs: [e, f]", "needs:\n      - e\n      - f"] {
            assert_eq!(
                ungathered(text(), "needs: f", needs),
                Vec::<&str>::new(),
                "{needs}"
            );
        }
        // Each half sharded is gathered: the base's shards need `gather base`.
        let both = sharded(&["1/2", "2/2"], run, "base");
        assert_eq!(rules(&both), Vec::<&str>::new());
        assert_eq!(
            rules(&both.replace("gather base", "gather head")),
            ["shards.not-gathered"]
        );
    }

    #[test]
    fn refuses_a_gather_the_required_check_can_pass_without() {
        let text = || sharded(&["1/2", "2/2"], r#"x --shard "$S" --ledger d"#, "head");
        let ungathered = |text: String, from: &str, to: &str| {
            assert!(text.contains(from), "{from}");
            rules(&text.replace(from, to))
        };
        // A gather that can pass the required check without running or failing: an if: of its
        // step's own, either side of its run:, continue-on-error on the step or the job, a
        // command that goes on past it, a job-level if: that can skip the required job, or a
        // gather in any job but the required one, though that job checks its result.
        let guard = "    if: ${{ !cancelled() }}\n";
        let moved = "  falsify:\n    if: ${{ !cancelled() }}\n    needs: h\n    steps:\n      - run: echo\n  \
                     h:\n    needs: f\n    steps:\n      - run: l/falsify gather head l";
        let gate = "  falsify:\n    if: ${{ !cancelled() }}\n    needs: f\n    steps:\n      - run: \
                    l/falsify gather head l";
        let checked = moved.replace("- run: echo", "- run: test ${{ needs.h.result }} = success");
        let skipped = moved
            .replace("- run: echo", "- run: echo ${{ needs.h.result }}")
            .replace("  h:\n    needs: f", "  h:\n    needs: f\n    if: false");
        for (from, to) in [
            (
                "- run: l/falsify gather",
                "- if: x\n        run: l/falsify gather",
            ),
            ("gather head l", "gather head l\n        if: x"),
            (
                "gather head l",
                "gather head l\n        continue-on-error: true",
            ),
            (
                "    needs: f\n    steps:\n      - run: l/falsify",
                "    needs: f\n    continue-on-error: true\n    steps:\n      - run: l/falsify",
            ),
            ("gather head l", "gather head l || true"),
            ("gather head l", "gather head l; true"),
            ("gather head l", "gather head l & wait"),
            (gate, moved),
            (gate, &gate.replace("  falsify:", "  h:")),
            (gate, &checked),
            (gate, &skipped),
            (guard, "    if: x\n"),
            (guard, "    if: false\n"),
            (guard, "    if: ${{ !cancelled() || true }}\n"),
            // None at all is success(): a failing shard skips the required job.
            (guard, ""),
        ] {
            assert_eq!(
                ungathered(text(), from, to),
                ["shards.gather-skippable"],
                "{to}"
            );
        }
        // The required job's `!cancelled()` on pull requests only, an `if` in the step's script,
        // and a script that runs more before the gather are all sound, as the fixture's
        // `!cancelled()` is.
        for (from, to) in [
            (
                guard,
                "    if: ${{ !cancelled() && github.event_name == 'pull_request' }}\n",
            ),
            (
                "- run: l/falsify gather head l",
                "- run: |\n          if: x\n          l/falsify gather head l",
            ),
            (
                "- run: l/falsify gather head l",
                "- run: |\n          chmod +x l/falsify\n\n          l/falsify gather head l",
            ),
        ] {
            assert_eq!(ungathered(text(), from, to), Vec::<&str>::new(), "{to}");
        }
    }

    #[test]
    fn holds_falsify_s_shards_to_every_share_once_as_it_holds_partitions() {
        // Each leg a falsify half, its shard handed to `--shard` through a variable.
        let shards = |legs: &[&str], step: &str| sharded(legs, step, "head");
        let run = r#"x --base main --shard "$S" --ledger d"#;
        assert_eq!(
            rules(&shards(&["1/3", "2/3", "3/3"], run)),
            Vec::<&str>::new()
        );
        assert_eq!(
            rules(&shards(&["1/3", "3/3"], run)),
            ["shards.not-every-slice"]
        );
        assert_eq!(
            rules(&shards(&["1/2", "2/2"], "x --shard 1/2 --ledger d")),
            ["shards.fixed"]
        );
        // Each half's legs are held apart: both halves in three shards, then the base's missing one.
        let base: String = ["1/3", "2/3", "3/3"]
            .iter()
            .flat_map(|leg| ["          - half: base x\n            shard: ", leg, "\n"])
            .collect();
        let both = shards(&["1/3", "2/3", "3/3"], run).replace("          - half: base\n", &base)
            + "      - run: l/falsify gather base l\n";
        assert_eq!(rules(&both), Vec::<&str>::new());
        assert_eq!(
            rules(&both.replace(
                "            shard: 2/3\n          - half: base x",
                "          - half: base x"
            )),
            ["shards.not-every-slice"]
        );
        // A `--shard` with no `shard: <k>/<n>` legs is another job's, which this doesn't hold.
        assert_eq!(rules(&job(&[], "x --shard 1/2")), Vec::<&str>::new());
    }

    /// A job `e` whose matrix gives its shards as `list`, written after `shard:`, and whose step,
    /// with the leg's shard in `SHARD`, is `step`.
    fn listed(list: &str, step: &str) -> String {
        format!(
            "name: CI\non: push\njobs:\n  e:\n    timeout-minutes: 30\n    strategy:\n      \
             matrix:\n        shard: {list}\n    steps:\n      - env:\n          \
             SHARD: ${{{{ matrix.shard }}}}\n        run: {step}\n"
        )
    }

    const SHARD_RUN: &str = r#"make test-e2e ARGS="--shard $SHARD/2""#;

    #[test]
    fn holds_a_list_of_shards_to_every_share_once_of_the_count_passed() {
        let run = SHARD_RUN;
        // Playwright counts shards from 1 and cargo-mutants from 0: a list of either, in any order
        // or form, with comments and blank lines, read through a variable or the matrix.
        for (list, step) in [
            ("[1, 2]", run),
            ("[2, 1]", run),
            ("[0, 1, 2, 3]", "x --shard $SHARD/4"),
            ("['1', \"2\", 3]", r#"x --shard "${SHARD}/3""#),
            ("[1, 2]", "x --shard ${{ matrix.shard }}/2"),
            ("[1, 2]", "x --shard=$SHARD/2"),
            ("[1, 2]  # two legs", run),
            ("\n          - 1\n          - 2", run),
            ("\n        - 1\n        - \"2\"", run),
            (
                "\n          # from 1\n          - 1\n\n          - 2  # last",
                run,
            ),
        ] {
            assert_eq!(
                rules(&listed(list, step)),
                Vec::<&str>::new(),
                "{list} {step}"
            );
        }
        // A leg left out, one repeated, one past the count, or a count the list doesn't fill: a
        // share of the tests runs nowhere, with every leg green. A count of any size is compared
        // as it is, and each --shard on a line is.
        for (list, step) in [
            ("[1]", run),
            ("[1]  # was [1, 2]", run),
            ("[1, 2]", "x --shard $SHARD/3"),
            ("[1, 1]", run),
            ("[1, 2, 3]", run),
            ("[0, 2]", run),
            ("[1, 2, 3]", "x --shard $SHARD/4"),
            ("\n          - 1", run),
            ("\n        - 1", run),
            ("\n          # from 1\n          - 1", run),
            ("[1, 2]", "x --shard $SHARD/18446744073709551615"),
            ("[1, 2]", "a --shard $SHARD/2 && b --shard $SHARD/3"),
        ] {
            assert_eq!(
                rules(&listed(list, step)),
                ["shards.list-not-every-slice"],
                "{list} {step}"
            );
        }
        // Legs as `include:` gives them, beside the list or alone, and less what `exclude:` drops;
        // a shard outside the matrix is no leg.
        let with = |list: &str, rest: &str| {
            listed(list, run).replace(
                &format!("        shard: {list}\n"),
                &format!("        shard: {list}\n{rest}"),
            )
        };
        let alone = |legs: &str| {
            listed("[1]", run).replace("        shard: [1]\n", &format!("        include:\n{legs}"))
        };
        for text in [
            alone("          - shard: 1\n          - shard: '2'  # second\n"),
            alone("        - shard: 1\n        - shard: 2\n"),
            with(
                "[1, 2]",
                "        include:\n          - shard: 1\n            warm: true\n",
            ),
            with("[1]", "        include:\n          - shard: 2\n"),
            with("[1, 2]", "        os: [a, b]\n")
                + "      - uses: x\n        with:\n          shard: 3\n",
        ] {
            assert_eq!(rules(&text), Vec::<&str>::new(), "{text}");
        }
        for text in [
            alone("          - shard: 2\n"),
            with("[1, 2]", "        exclude:\n          - shard: 2\n"),
        ] {
            assert_eq!(rules(&text), ["shards.list-not-every-slice"], "{text}");
        }
    }

    #[test]
    fn flags_a_listed_shard_passed_without_the_leg_s_own() {
        for step in [
            "x --shard 1/2",
            "x --shard $SHARD",
            "x --shard $SHARDS/2",
            "x --shard $OTHER/2",
            "x --shard $SHARD/$N",
            "a --shard $SHARD/2; b --shard 1/2",
        ] {
            assert_eq!(
                rules(&listed("[1, 2]", step)),
                ["shards.list-fixed"],
                "{step}"
            );
        }
        // The leg's shard by a quoted carrier is its own; a comment, a flag that only starts
        // `--shard`, and a --shard in a job that lists no shards pass nothing it holds.
        let quoted = listed("[1, 2]", SHARD_RUN).replace(
            "SHARD: ${{ matrix.shard }}",
            "SHARD: \"${{ matrix.shard }}\"",
        );
        assert_eq!(rules(&quoted), Vec::<&str>::new());
        for step in [
            format!("{SHARD_RUN}\n        # x --shard 1/2"),
            format!("{SHARD_RUN} --sharded 1/2"),
        ] {
            assert_eq!(
                rules(&listed("[1, 2]", &step)),
                Vec::<&str>::new(),
                "{step}"
            );
        }
        assert_eq!(rules(&job(&[], "x --shard 1/2")), Vec::<&str>::new());
    }

    #[test]
    fn flags_a_leg_s_shard_passed_over_a_count_its_matrix_lists_in_no_form_it_reads() {
        // Forms of a list this doesn't read: it fails rather than let a share go unseen.
        for list in [
            "${{ fromJSON('[1, 2]') }}",
            "[a, b]",
            "[\n          1, 2]",
            "[\"1/2\", \"2/2\"]",
        ] {
            assert_eq!(
                rules(&listed(list, SHARD_RUN)),
                ["shards.list-unread"],
                "{list}"
            );
        }
        let mapping = listed("[1, 2]", SHARD_RUN).replace(
            "      matrix:\n        shard: [1, 2]\n",
            "      matrix: { shard: [1, 2] }\n",
        );
        assert_eq!(rules(&mapping), ["shards.list-unread"]);
        // A job that passes no leg's shard over a count is no listed job's to hold.
        assert_eq!(
            rules(&listed("[a, b]", "x --shard 1/2")),
            Vec::<&str>::new()
        );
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
