//! falsify's Rust half: it judges each Rust test a branch adds by the mutants of the code the
//! branch changed, in the run the vitest half starts. It runs only in a sandbox,
//! and every run of cargo it starts goes through `scripts/xtask.sh capped`, whose time cap is the
//! run's limit: it sends no signal itself. A SIGINT, SIGTERM or SIGHUP stops it once the command it
//! is running ends, and it removes its worktree; a SIGKILL leaves the worktree locked under its pid,
//! for the next run's sweep.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bazhen_rails::LEFT_RUNNING;
use bazhen_rails::cargo_config::{self, Read};
use bazhen_rails::{Env, gate_env::gate_env};
use serde_json::Value;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use crate::build_scope::{Scope, scope_names_shadow, scope_of};
use crate::guards::breaks_of;
use crate::moved_rust::{Tree, matched, moved_lines, shown, source_refusal};
use crate::moved_targets::{Side, Sides, TargetRoot, exact_renames, moved_targets, moved_tests};
use crate::mutants::{Mutant, unmutate};
use crate::nextest::{
    RustTest, TestEvent, added_rust_tests, filterable, left_out_ids, libtest_targets,
    nextest_filter, packages_of, rust_test_ids, test_events, test_filter,
};
use crate::port::{
    added_fn_names, changed_files, is_product_rust, package_name, port_paths, port_refusal,
    test_binary_of, test_name,
};
use crate::runner::{Ran, Runner};
use crate::shard::{Assignment, Shard, assign};
use crate::spread::{Facts, Here, MutantShare};
use crate::test_code::{TestCode, failed_on_assertion};
use crate::worktrees::Worktree;

mod breaks;
mod cut;
mod fallback;
mod records;

use cut::{Cut, Cuts};
use fallback::base_listing;
pub use fallback::{Fallback, ListedAt};

/// The most mutants run for one branch: a count, the same on every machine, though
/// [`RUST_DEADLINE`] can stop a slow machine sooner.
pub const MAX_MUTANTS: usize = 100;
/// The folder name every falsify worktree starts with, which the sweep looks for.
pub const WORKTREE_PREFIX: &str = "bz-falsify-";
/// The least a Rust test run under a mutant may take, build included, unless
/// `FALSIFY_RUST_TIMEOUT_MS` sets it exactly: see [`mutant_run_ms`].
const RUN_TIMEOUT_MS: u64 = 300_000;
/// The unmutated runs' limit, build included, in multiples of [`RUN_TIMEOUT_MS`]: they run once,
/// and each test in them has [`TEST_LIMIT_MOST`]. A run under a mutant may take as long at most.
pub(crate) const UNMUTATED_RUN_SCALE: u64 = 3;
/// The longest a new test may run unmutated, and under a mutant.
const TEST_LIMIT_MOST: Duration = Duration::from_secs(120);
/// The least a test may run under a mutant, so a mutant that hangs a quick test ends it soon.
const TEST_LIMIT_LEAST: Duration = Duration::from_secs(10);
/// A test's limit under a mutant, in multiples of its unmutated time, measured in the same run on
/// the same machine, so the limit moves with the machine's speed. That time is one sample, taken
/// beside other tests, so a verdict can still differ between runs, but only safely: a test ended
/// at its limit is INVALID, never KILLED.
const TEST_LIMIT_SCALE: u32 = 4;
/// How long the Rust half may go on starting mutants, counted from when it starts, so listing and
/// the unmutated runs count against it. A mutant that started runs to its end and counts; the
/// tests none has killed by then are INVALID. It leaves the rest of falsify's 120 min to the
/// vitest half, which runs after. A slower machine runs fewer mutants, which can ask for more
/// controls but never credits a kill: a timeout never kills.
pub const RUST_DEADLINE: Duration = Duration::from_mins(75);
const TIMEOUT_VAR: &str = "FALSIFY_RUST_TIMEOUT_MS";
/// The limit on listing tests or mutants.
pub(crate) const LIST_TIME: &str = "900s";
/// The limit on writing the protocol's shadow, as the vitest half's on each cargo step.
pub(crate) const SHADOW_TIME: &str = "900s";
/// The memory cap on each run, inside the falsify task's own.
pub(crate) const RUN_MEMORY: &str = "8G";
/// nextest's libtest JSON is experimental; the version pins its shape.
pub(crate) const LIBTEST_JSON_VERSION: &str = "0.1";
pub use records::{Records, check_records};

pub(crate) use bazhen_rails::TEST_BUILD;
/// git's location variables, which would point git elsewhere.
const GIT_LOCATION_VARS: [&str; 6] = [
    "GIT_DIR",
    "GIT_INDEX_FILE",
    "GIT_WORK_TREE",
    "GIT_PREFIX",
    "GIT_OBJECT_DIRECTORY",
    "GIT_COMMON_DIR",
];
/// `pnpm install`'s arguments, then each mode it tries in turn, as the vitest half installs its
/// worktree's: a Rust test may run the tree's TypeScript.
pub(crate) const INSTALL_ARGS: [&str; 3] = ["install", "--frozen-lockfile", "--ignore-scripts"];
pub(crate) const INSTALL_MODES: [&str; 2] = ["--offline", "--prefer-offline"];
/// The limit on each pnpm command of the install.
pub(crate) const INSTALL_TIME: &str = "120s";

/// What a test's judging came to: a mutant killed it, every break of its controls held, or
/// neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Killed,
    /// Added by a commit whose `Port:` trailers name the TypeScript test files it deletes, and
    /// passing unmutated.
    Ported,
    /// A base test a `Moved:` trailer names, its source unchanged, passing unmutated.
    Moved,
    Controlled,
    Invalid,
}

/// A new test's verdict, with the note falsify prints after its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub test: RustTest,
    pub outcome: Outcome,
    pub note: String,
    /// Its name can't be run alone, so neither a mutant nor a control can judge it until it is
    /// renamed.
    pub rename: bool,
}

/// What judging the branch's Rust tests came to.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Judgement {
    pub verdicts: Vec<Verdict>,
    /// Mutants whose patch left their file as it was, so they never ran.
    pub unapplied: Vec<String>,
    pub timed_out: Vec<String>,
    pub memory_killed: Vec<String>,
    /// Each run without a mutant that left processes running, with no test ended to explain it.
    pub leaked: Vec<String>,
    pub ran: usize,
    pub total: usize,
    /// The limit on each run under a mutant, build included, in ms.
    pub mutant_run_ms: u64,
    /// Where the tests were listed in place of the base, whose tests don't list.
    pub base: Option<Fallback>,
    /// New tests the default filter leaves out, which no run of the default profile runs, so
    /// they are neither run nor judged.
    pub skipped: Vec<RustTest>,
    /// New tests another shard judges.
    pub elsewhere: Vec<RustTest>,
    /// What every shard of a sharded run must agree on, or `None` for a run without shards.
    pub assignment: Option<Assignment>,
    /// Tests that passed unmutated and are the mutants' to judge, which the shards' mutants
    /// judge together, when gathered.
    pub deferred: Vec<RustTest>,
    /// What a shard's mutants came to for each test they judge, or `None` for a run without
    /// shards.
    pub mutants: Option<MutantShare>,
}

/// Why the branch's Rust tests weren't judged.
#[derive(Debug, thiserror::Error)]
pub enum Unjudged {
    /// They can't be, for the reason it says to the person running falsify.
    #[error("{0}")]
    Refused(String),
    /// A file couldn't be read or written, or a command started.
    #[error("falsify: {0}")]
    Io(#[from] io::Error),
    /// What a reader gave can't be read as what it should be.
    #[error("falsify: {0}")]
    Unreadable(#[from] crate::Unreadable),
    /// A pattern falsify reads with didn't build.
    #[error("falsify: {0}")]
    Pattern(#[from] crate::text::BadPattern),
    /// A SIGINT, SIGTERM or SIGHUP, whose number it holds, stopped the run.
    #[error("falsify: stopped by signal {0}")]
    Stopped(i32),
}

/// The signal that asked the run to stop, or 0. Set from a handler that does nothing else.
static STOP: AtomicUsize = AtomicUsize::new(0);

/// Has a SIGINT, SIGTERM or SIGHUP stop the run where its current command ends, rather than
/// end the process: the same signal, sent to the process group, reaches that command, and capped
/// stops what it ran before it exits. The run then removes its worktree.
pub(crate) fn stop_on_signals() -> Result<(), Unjudged> {
    for signal in [SIGINT, SIGTERM, SIGHUP] {
        signal_hook::flag::register_usize(signal, &STOP, signal.unsigned_abs() as usize)?;
    }
    Ok(())
}

/// The signal that stopped the run, if one did.
#[must_use]
pub fn stopped_by() -> Option<i32> {
    i32::try_from(STOP.load(Ordering::SeqCst))
        .ok()
        .filter(|signal| *signal != 0)
}

pub(crate) fn unless_stopped() -> Result<(), Unjudged> {
    stopped_by().map_or(Ok(()), |signal| Err(Unjudged::Stopped(signal)))
}

/// Where a judgement runs: the repository judged, falsify's own tree, the base and HEAD, and the
/// caller's environment.
#[derive(Debug)]
pub struct Branch {
    pub top: PathBuf,
    /// The tree falsify was built from, whose `scripts/xtask.sh` runs capped.
    pub rail_root: PathBuf,
    pub base: String,
    pub head: String,
    pub env: Env,
    /// The shard of the new tests this run judges, or `None` for all of them.
    pub shard: Option<Shard>,
}

/// The caller's environment less git's location variables.
pub(crate) fn isolated(env: &Env) -> Env {
    env.iter()
        .filter(|(name, _)| !GIT_LOCATION_VARS.iter().any(|v| name.as_os_str() == *v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// `git <args>` in `dir`: what it printed, or a refusal of the run saying what it said.
pub(crate) fn git(args: &[&str], dir: &Path, env: &Env) -> Result<String, Unjudged> {
    git_said(args, dir, env)?.map_err(|(_, said)| {
        Unjudged::Refused(format!("falsify: git {} failed: {said}", args.join(" ")))
    })
}

/// `git <args>` in `dir`: what it printed, or its exit code and what it said on stderr when it
/// failed. `git apply` exits 1 for a patch it won't take, and 128 for a git that couldn't run.
pub(crate) fn git_said(
    args: &[&str],
    dir: &Path,
    env: &Env,
) -> Result<Result<String, (Option<i32>, String)>, Unjudged> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_clear()
        .envs(isolated(env))
        .stdin(Stdio::null())
        .output()?;
    Ok(if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err((
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        ))
    })
}

/// The milliseconds `FALSIFY_RUST_TIMEOUT_MS` gives, from 1 to 2^31 - 1, or the default.
pub(crate) fn run_timeout_ms(env: &Env) -> Result<u64, Unjudged> {
    timeout_from(env, TIMEOUT_VAR, RUN_TIMEOUT_MS)
}

/// A run under a mutant's limit, build included: half again as long as the unmutated run took,
/// from `least_ms` to [`UNMUTATED_RUN_SCALE`] times it, so a branch whose tests take long
/// unmutated isn't cut short under every mutant.
pub(crate) fn mutant_run_ms(least_ms: u64, unmutated: Duration) -> u64 {
    let took = u64::try_from(unmutated.as_millis()).unwrap_or(u64::MAX);
    (took.saturating_mul(3) / 2).clamp(least_ms, least_ms.saturating_mul(UNMUTATED_RUN_SCALE))
}

/// The milliseconds the variable `name` gives, from 1 to 2^31 - 1, or `fallback` when it is unset
/// or empty.
pub(crate) fn timeout_from(env: &Env, name: &str, fallback: u64) -> Result<u64, Unjudged> {
    let Some(value) = env.get(&OsString::from(name)) else {
        return Ok(fallback);
    };
    let value = value.to_string_lossy();
    if value.is_empty() {
        return Ok(fallback);
    }
    let max = (1_u64 << 31) - 1;
    value
        .parse::<u64>()
        .ok()
        .filter(|ms| value.bytes().all(|b| b.is_ascii_digit()) && (1..=max).contains(ms))
        .ok_or_else(|| {
            Unjudged::Refused(format!(
                "{name} is a whole number of ms from 1 to {max}, not \"{value}\""
            ))
        })
}

/// `ms` in seconds, as falsify says them: `300`, or `1.5`.
pub(crate) fn seconds(ms: u64) -> String {
    if ms.is_multiple_of(1000) {
        (ms / 1000).to_string()
    } else {
        format!(
            "{}.{}",
            ms / 1000,
            format!("{:03}", ms % 1000).trim_end_matches('0')
        )
    }
}

/// What a run without a mutant left running, judged.
#[derive(Debug, PartialEq, Eq)]
enum Leftover {
    /// A test of the run was ended at its time limit, so it died before it could stop what it
    /// started; only said.
    Excused(String),
    /// A test's own leak, which fails falsify.
    Leaked(String),
}

/// What `tried`, a run of `tests` named `which` without a mutant, left running: nothing, a leak,
/// or what a test ended at a time limit left, whether capped ended the run or nextest ended the
/// test.
fn leftover_verdict(
    tried: &Ran,
    tests: &[RustTest],
    which: &str,
    targets: &BTreeMap<String, String>,
) -> Option<Leftover> {
    let left = tried.left.as_ref()?;
    let ended = tried.timed_out
        || test_events(&tried.out, targets)
            .iter()
            .any(TestEvent::timed_out);
    let names: Vec<String> = tests.iter().map(RustTest::key).collect();
    let what = format!(
        "the {which} run of {} left {left} running",
        names.join(", ")
    );
    Some(if ended {
        Leftover::Excused(what)
    } else {
        Leftover::Leaked(what)
    })
}

/// Says `line` on stderr, as falsify tells of its progress.
pub(crate) fn say(line: &str) {
    // Nothing is left to tell of a stderr that can't be written.
    let _ = writeln!(io::stderr(), "{line}");
}

/// `duration` in whole minutes, where it is some, else in seconds.
pub(crate) fn span(duration: Duration) -> String {
    let secs = duration.as_secs();
    if secs >= 60 && secs.is_multiple_of(60) {
        format!("{} min", secs / 60)
    } else {
        format!(
            "{} s",
            seconds(duration.as_millis().try_into().unwrap_or(u64::MAX))
        )
    }
}

pub(crate) fn counted(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

/// The command that installs `tool` at the version `rust-tools.json` pins.
fn install_command(top: &Path, tool: &str) -> String {
    let pins: BTreeMap<String, String> =
        fs::read_to_string(top.join("crates/bazhen-xtask/rust-tools.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
    format!(
        "cargo install --locked {tool}@{}",
        pins.get(tool).map_or("", String::as_str)
    )
}

/// The last lines of a command's output, as [`crate::text::indented_tail`] gives them, or why it
/// couldn't, should a pattern of falsify's not build.
pub(crate) fn indented_tail(text: &str) -> String {
    crate::text::indented_tail(text).unwrap_or_else(|bad| format!("  ({bad})"))
}

/// A capped command's output less the lines of capped's report that say how much memory it used,
/// which crowd out what the command said. Any other line of capped's, such as one saying it
/// stopped or killed the command and why, stays.
pub(crate) fn without_capped_report(said: &str) -> String {
    said.lines()
        .filter(|line| {
            !line.starts_with("capped: peak ")
                && !line.starts_with("capped: under the enclosing run's ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What capped's report says its command left running, as "N process(es)" or the names it
/// counted, or `None` when it says nothing was.
pub(crate) fn left_running(report: &str) -> Option<String> {
    report.lines().find_map(|line| {
        let rest = line.strip_prefix("capped: stopped ")?;
        let (n, names) = rest.split_once(LEFT_RUNNING)?;
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(match names.strip_prefix(": ") {
            Some(names) if !names.is_empty() => names.to_owned(),
            _ => format!("{n} process(es)"),
        })
    })
}

/// The gates' environment for cargo, from `env`, building into falsify's own target folder in the
/// repository at `top`.
pub(crate) fn cargo_env(top: &Path, env: &Env) -> Env {
    let mut env = gate_env(isolated(env));
    env.insert(
        "CARGO_TARGET_DIR".into(),
        top.join("target/falsify").into_os_string(),
    );
    env
}

/// How long the build cargo reported in `report` took, as it says it.
pub(crate) fn built_in(report: &str) -> Option<String> {
    report.lines().find_map(|line| {
        let rest = line.trim_start().strip_prefix("Finished `")?;
        let (_, took) = rest.split_once(" target(s) in ")?;
        Some(took.trim().to_owned())
    })
}

/// Why falsify won't run cargo in the temporary worktree `dir` while it does `what`, if it won't:
/// a cargo config outside the worktree, in a folder above it or the cargo home `env` names, that
/// could change what cargo builds or runs.
pub(crate) fn cargo_config_refused(dir: &Path, env: &Env, what: &str) -> Option<Unjudged> {
    let cargo_home = env.get(&OsString::from("CARGO_HOME")).map_or_else(
        || {
            PathBuf::from(
                env.get(&OsString::from("HOME"))
                    .cloned()
                    .unwrap_or_default(),
            )
            .join(".cargo")
        },
        PathBuf::from,
    );
    let read: Read<'_> = &|path| match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    };
    let unsafe_config =
        cargo_config::config_failures(&cargo_config::outside_configs(dir, &cargo_home), read);
    (!unsafe_config.is_empty()).then(|| {
        Unjudged::Refused(format!(
            "falsify: cargo would read this config while it {what} in a temporary worktree under \
             {}:\n{}",
            dir.parent().unwrap_or(dir).display(),
            unsafe_config.join("\n")
        ))
    })
}

/// What a run of tests may take: the run, build included, and each test in it, as the nextest
/// profile `falsify` has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Limits {
    pub(crate) run_ms: u64,
    pub(crate) profile: String,
}

impl Limits {
    /// The unmutated runs': every test has [`TEST_LIMIT_MOST`].
    pub(crate) fn unmutated(run_ms: u64) -> Self {
        Self {
            run_ms,
            profile: profile(TEST_LIMIT_MOST, &[], false),
        }
    }

    /// A run under a mutant: each of `tests` has [`test_limit`] of how long it took unmutated. A
    /// run `fail_fast` ends at its first failing test, for a judge that needs only one.
    pub(crate) fn under_mutants(
        run_ms: u64,
        tests: &[(RustTest, Option<Duration>)],
        fail_fast: bool,
    ) -> Self {
        let longer: Vec<(String, Duration)> = tests
            .iter()
            .map(|(test, took)| (test_filter(test), test_limit(*took)))
            .filter(|(_, limit)| *limit > TEST_LIMIT_LEAST)
            .collect();
        Self {
            run_ms,
            profile: profile(TEST_LIMIT_LEAST, &longer, fail_fast),
        }
    }
}

/// A test's limit under a mutant: [`TEST_LIMIT_SCALE`] times how long it took unmutated, in whole
/// seconds up, from [`TEST_LIMIT_LEAST`] to [`TEST_LIMIT_MOST`].
fn test_limit(took: Option<Duration>) -> Duration {
    let scaled = took.unwrap_or_default().saturating_mul(TEST_LIMIT_SCALE);
    let whole = scaled.as_secs() + u64::from(scaled.subsec_nanos() > 0);
    Duration::from_secs(whole).clamp(TEST_LIMIT_LEAST, TEST_LIMIT_MOST)
}

/// The nextest profile `falsify`: every test ended at `limit`, but each test of `longer`, selected
/// by its filter, at its own. A test of a mutant that loops then ends, not the whole run. With
/// `fail_fast`, the run ends at its first failing test.
fn profile(limit: Duration, longer: &[(String, Duration)], fail_fast: bool) -> String {
    let ends_at = |d: &Duration| {
        format!(
            "slow-timeout = {{ period = \"{}s\", terminate-after = 1 }}\n",
            d.as_secs()
        )
    };
    let overrides: Vec<String> = longer
        .iter()
        .map(|(filter, limit)| {
            format!(
                "\n[[profile.falsify.overrides]]\nfilter = '{filter}'\n{}",
                ends_at(limit)
            )
        })
        .collect();
    format!(
        "[profile.falsify]\n{}fail-fast = {fail_fast}\n{}",
        ends_at(&limit),
        overrides.concat()
    )
}

/// Which tests a run's results show passing: an `ok`, and nothing else for the same test.
fn passing(events: &[TestEvent]) -> impl Fn(&RustTest) -> bool + use<> {
    let ok: BTreeSet<String> = events
        .iter()
        .filter(|e| e.event == "ok")
        .map(|e| e.test.clone())
        .collect();
    let not: BTreeSet<String> = events
        .iter()
        .filter(|e| e.event != "ok" && e.event != "started")
        .map(|e| e.test.clone())
        .collect();
    move |t| ok.contains(&t.key()) && !not.contains(&t.key())
}

/// The new tests the branch's `Port:` commits add, each with the note its verdict takes. A test is
/// one a commit adds when its `fn` line is in an integration test file the commit adds, unchanged
/// at HEAD, and its target is that file's test binary. A commit that also changes a crate's own
/// source ports nothing: its tests are judged as any new test is. A `Port:` line naming anything
/// but a `*.test.ts` file its own commit deletes, and HEAD lacks, refuses the run.
fn ported(
    runner: &Runner,
    branch: &Branch,
    added: &[RustTest],
) -> Result<BTreeMap<String, String>, Unjudged> {
    let dir = &runner.dir;
    let env = &branch.env;
    let range = format!("{}..{}", branch.base, branch.head);
    let log = git(&["log", "--format=%H%x1f%B%x1e", &range], dir, env)?;
    let mut taken = BTreeMap::new();
    for entry in log.split('\x1e') {
        let Some((commit, message)) = entry.trim_start().split_once('\x1f') else {
            continue;
        };
        let paths = port_paths(message);
        if paths.is_empty() {
            continue;
        }
        let short = commit.get(..12).unwrap_or(commit);
        let changes = changed_files(&git(
            &[
                "diff-tree",
                "--no-commit-id",
                "-r",
                "--no-renames",
                "--name-status",
                commit,
            ],
            dir,
            env,
        )?);
        let at_head = |path: &str| {
            git(
                &["cat-file", "-e", &format!("{}:{path}", branch.head)],
                dir,
                env,
            )
            .is_ok()
        };
        if let Some(refusal) = port_refusal(short, &paths, &changes, at_head) {
            return Err(Unjudged::Refused(refusal));
        }
        if let Some((_, source)) = changes.iter().find(|(_, path)| is_product_rust(path)) {
            say(&format!(
                "falsify: commit {short} ports {} but also changes {source}, so the Rust tests it \
                 adds are judged as any new test is",
                paths.join(", ")
            ));
            continue;
        }
        for (_, file) in changes.iter().filter(|(status, _)| *status == 'A') {
            let Some((krate, bin)) = test_binary_of(file) else {
                continue;
            };
            let unchanged = git(
                &["diff", "--quiet", commit, &branch.head, "--", file],
                dir,
                env,
            );
            let manifest = git(
                &["show", &format!("{}:{krate}/Cargo.toml", branch.head)],
                dir,
                env,
            );
            let (Ok(_), Ok(manifest)) = (unchanged, manifest) else {
                continue;
            };
            let Some(package) = package_name(&manifest) else {
                continue;
            };
            let target = format!("{package}::{bin}");
            let names = added_fn_names(&git(
                &["show", "--format=", "--no-color", commit, "--", file],
                dir,
                env,
            )?);
            for t in added
                .iter()
                .filter(|t| t.target == target && names.contains(test_name(&t.path)))
            {
                taken
                    .entry(t.key())
                    .or_insert_with(|| format!(" (ported: {short} deletes {})", paths.join(", ")));
            }
        }
    }
    Ok(taken)
}

fn invalid(test: &RustTest, why: &str) -> Verdict {
    Verdict {
        test: test.clone(),
        outcome: Outcome::Invalid,
        note: format!(" (Rust: {why}; needs a control)"),
        rename: false,
    }
}

/// Why `test`'s name keeps it from running alone, if it does.
fn unrunnable(
    test: &RustTest,
    at_base: &BTreeSet<String>,
    shared: &dyn Fn(&RustTest) -> bool,
) -> Option<&'static str> {
    if at_base.contains(&test.key()) {
        Some("the base has a test of that name in its crate")
    } else if shared(test) {
        Some("another new test in its crate has that name")
    } else if !filterable(test) {
        Some("its name can't be selected to run alone")
    } else {
        None
    }
}

fn to_rename(test: &RustTest, why: &str) -> Verdict {
    Verdict {
        test: test.clone(),
        outcome: Outcome::Invalid,
        note: format!(" (Rust: {why}; rename it)"),
        rename: true,
    }
}

fn unheld(test: &RustTest, why: &str) -> Verdict {
    Verdict {
        test: test.clone(),
        outcome: Outcome::Invalid,
        note: format!(" (its control doesn't hold: {why})"),
        rename: false,
    }
}

/// Judges each new Rust test of `branch` in a worktree of its own: listed at the base and at
/// HEAD, the new ones are the difference, each judged by the mutants of the changed code.
///
/// # Errors
///
/// What kept the tests from being listed or judged, said as falsify says it.
pub fn judge(branch: &Branch) -> Result<Judgement, Unjudged> {
    judge_at_most(branch, MAX_MUTANTS)
}

/// [`judge`], running at most `max_mutants` mutants: for tests, which cross the cap with a few
/// mutants rather than [`MAX_MUTANTS`]. A real run always judges by [`MAX_MUTANTS`], which
/// nothing it is given can lower.
///
/// # Errors
///
/// What kept the tests from being listed or judged, said as falsify says it.
pub fn judge_at_most(branch: &Branch, max_mutants: usize) -> Result<Judgement, Unjudged> {
    let start = Instant::now();
    judge_within(branch, max_mutants, RUST_DEADLINE, &|| start.elapsed())
}

/// [`judge_at_most`], starting no mutant once `elapsed` gives `deadline` or more: for tests, which
/// pass a clock of their own, rather than the time since [`judge`] started, and a deadline other
/// than [`RUST_DEADLINE`].
///
/// # Errors
///
/// What kept the tests from being listed or judged, said as falsify says it.
pub fn judge_within(
    branch: &Branch,
    max_mutants: usize,
    deadline: Duration,
    elapsed: &dyn Fn() -> Duration,
) -> Result<Judgement, Unjudged> {
    stop_on_signals()?;
    let timeout_ms = run_timeout_ms(&branch.env)?;
    let tmp = branch
        .env
        .get(&OsString::from("TMPDIR"))
        .filter(|t| !t.is_empty())
        .map_or_else(std::env::temp_dir, PathBuf::from);
    let dir = tmp.join(format!(
        "{WORKTREE_PREFIX}{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos())
    ));
    if let Some(refused) = cargo_config_refused(&dir, &branch.env, "runs the Rust tests") {
        return Err(refused);
    }
    // A worktree of the base, then HEAD.
    let worktree = Worktree::add(&branch.top, &branch.env, &dir, &branch.base)?;
    let runner = Runner {
        dir: worktree.dir.clone(),
        scratch: worktree.dir.clone(),
        rail_root: branch.rail_root.clone(),
        env: branch.env.clone(),
        cargo_env: cargo_env(&branch.top, &branch.env),
        timeout_ms,
        timeout_set: branch
            .env
            .get(&OsString::from(TIMEOUT_VAR))
            .is_some_and(|value| !value.is_empty()),
    };
    let at_merge_base = runner.list_said(&Scope::Workspace.args())?;
    git(
        &["checkout", "--quiet", "--detach", &branch.head],
        &dir,
        &branch.env,
    )?;
    let Some(after) = runner.list_tests(&Scope::Workspace)? else {
        return Err(Unjudged::Refused(format!(
            "falsify: `cargo-nextest nextest list` failed at HEAD, so the Rust tests the branch \
             adds are unknown. Run `make test-rust` there to see why; if cargo-nextest is \
             missing, install it: {}",
            install_command(&branch.rail_root, "cargo-nextest")
        )));
    };
    let (at_base, fallback) = base_listing(&runner, branch, at_merge_base, (deadline, elapsed))?;
    let at_head = rust_test_ids(&after).map_err(|e| Unjudged::Refused(e.to_string()))?;
    let left_out: BTreeSet<String> = left_out_ids(&after)
        .map_err(|e| Unjudged::Refused(e.to_string()))?
        .into_iter()
        .collect();
    let added = added_unmoved(branch, &at_base, &at_head)?;
    let (skipped, added): (Vec<RustTest>, Vec<RustTest>) =
        added.into_iter().partition(|t| left_out.contains(&t.key()));
    let log = git(
        &[
            "log",
            "--format=%H%x00%B%x00",
            &format!("{}..{}", branch.base, branch.head),
        ],
        &branch.top,
        &branch.env,
    )?;
    let moved = moved_by_trailers(branch, &log, (&added, &skipped), (&at_base, &at_head))?;
    let at_base: BTreeSet<String> = at_base.into_iter().collect();
    if added.is_empty() {
        return Ok(Judgement {
            base: fallback,
            assignment: branch
                .shard
                .map(|_| Assignment::of(&BTreeMap::new(), &BTreeSet::new(), &keys_of(&skipped))),
            skipped,
            ..Judgement::default()
        });
    }
    let breaks = breaks::rust_breaks(&breaks_of(&log), &added);
    if let Some(refused) = breaks::too_many(&breaks) {
        return Err(Unjudged::Refused(refused));
    }
    let share = share_of(branch.shard, added, breaks, skipped);
    let judged = if share.added.is_empty() {
        Ok(Judgement::default())
    } else {
        mutate(
            &runner,
            branch,
            &after,
            (&share.added, &share.breaks, &moved),
            &at_base,
            (max_mutants, deadline, elapsed),
        )
    };
    drop(worktree);
    judged.map(|judged| Judgement {
        base: fallback,
        skipped: share.skipped,
        elsewhere: share.elsewhere,
        assignment: share.assignment.map(|a| a.joined(judged.assignment)),
        ..judged
    })
}

/// What one run of the Rust half judges of the branch's new tests.
struct Share {
    added: Vec<RustTest>,
    breaks: Vec<breaks::RustBreak>,
    /// The new tests another shard judges.
    elsewhere: Vec<RustTest>,
    /// The new tests the default filter leaves out, which the first shard alone tells of.
    skipped: Vec<RustTest>,
    assignment: Option<Assignment>,
}

/// `shard`'s share of the new tests `added`, their `breaks` and the `skipped`: all of them
/// without a shard.
fn share_of(
    shard: Option<Shard>,
    added: Vec<RustTest>,
    breaks: Vec<breaks::RustBreak>,
    skipped: Vec<RustTest>,
) -> Share {
    let Some(shard) = shard else {
        return Share {
            added,
            breaks,
            elsewhere: Vec::new(),
            skipped,
            assignment: None,
        };
    };
    let judged: Vec<BTreeSet<String>> = breaks
        .iter()
        .map(|b| b.tests.iter().map(RustTest::key).collect())
        .collect();
    let shard_of = assign(&keys_of(&added), &judged, shard.count);
    let by_breaks: BTreeSet<String> = judged.into_iter().flatten().collect();
    let assignment = Assignment::of(&shard_of, &by_breaks, &keys_of(&skipped));
    let (mut added, breaks, elsewhere) = breaks::of_shard(shard, &shard_of, added, breaks);
    // Each shard runs its share of the mutants against every test they judge, shard 1's all.
    if !shard.is_first() {
        added.extend(
            (elsewhere.iter())
                .filter(|t| !by_breaks.contains(&t.key()))
                .cloned(),
        );
    }
    if added.is_empty() {
        say("falsify: no new Rust test is this shard's to judge");
    }
    Share {
        added,
        breaks,
        elsewhere,
        skipped: if shard.is_first() {
            skipped
        } else {
            Vec::new()
        },
        assignment: Some(assignment),
    }
}

/// Each test target HEAD has that is a base target moved whole, by the name nextest gives it,
/// mapped to the base's name for it.
fn moved_target_names(branch: &Branch) -> Result<BTreeMap<String, String>, Unjudged> {
    let (top, env) = (&branch.top, &branch.env);
    let raw = git(
        &[
            "diff",
            "--raw",
            "-z",
            "--no-abbrev",
            "-M100%",
            &branch.base,
            &branch.head,
        ],
        top,
        env,
    )?;
    let rev = |side| match side {
        Side::Base => branch.base.as_str(),
        Side::Head => branch.head.as_str(),
    };
    let files = |side, root: &TargetRoot| {
        let listed = git(
            &[
                "ls-tree",
                "-r",
                "-z",
                "--name-only",
                rev(side),
                "--",
                &root.path(),
            ],
            top,
            env,
        )
        .ok()?;
        Some(
            listed
                .split('\0')
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    };
    let text = |side, path: &str| git(&["show", &format!("{}:{path}", rev(side))], top, env).ok();
    Ok(moved_targets(
        &exact_renames(&raw),
        &Sides {
            files: &files,
            text: &text,
        },
    ))
}

/// The tests HEAD lists and the base doesn't, less those of a target moved whole, which are the
/// base's under its old name.
fn added_unmoved(
    branch: &Branch,
    at_base: &[String],
    at_head: &[String],
) -> Result<Vec<RustTest>, Unjudged> {
    let moved_from = moved_target_names(branch)?;
    let (moved, added) = moved_tests(
        added_rust_tests(at_base, at_head),
        at_base,
        at_head,
        &moved_from,
    );
    say_moved(&moved, &moved_from);
    Ok(added)
}

/// The new tests of `added` the branch's `Moved:` trailers show are a base test, its source
/// unchanged, each mapped to the note its verdict prints. Says how many tests each trailer moves
/// and why each test it covers but doesn't move is judged.
///
/// # Errors
///
/// A trailer that can't be read, or that names no new test or no test of the base's.
fn moved_by_trailers(
    branch: &Branch,
    log: &str,
    (added, left_out): (&[RustTest], &[RustTest]),
    (at_base, at_head): (&[String], &[String]),
) -> Result<BTreeMap<String, String>, Unjudged> {
    let lines = moved_lines(log).map_err(Unjudged::Refused)?;
    if lines.is_empty() {
        return Ok(BTreeMap::new());
    }
    let found =
        matched(&lines, (added, left_out), (at_base, at_head)).map_err(Unjudged::Refused)?;
    let (top, env) = (&branch.top, &branch.env);
    let rev = |side| match side {
        Side::Base => branch.base.as_str(),
        Side::Head => branch.head.as_str(),
    };
    let read: RefCell<BTreeMap<(bool, String), Option<String>>> = RefCell::default();
    let text = |side, path: &str| {
        let key = (side == Side::Base, path.to_owned());
        if let Some(held) = read.borrow().get(&key) {
            return held.clone();
        }
        let got = git(&["show", &format!("{}:{path}", rev(side))], top, env).ok();
        read.borrow_mut().insert(key, got.clone());
        got
    };
    let crates = |side| {
        git(
            &["ls-tree", "-d", "--name-only", rev(side), "crates/"],
            top,
            env,
        )
        .map_or_else(
            |_| Vec::new(),
            |listed| listed.lines().map(str::to_owned).collect(),
        )
    };
    let tree = Tree {
        text: &text,
        crates: &crates,
    };
    let mut refused = found.refused;
    let mut moved = BTreeMap::new();
    let mut per_line: BTreeMap<String, usize> = BTreeMap::new();
    for claim in found.claims {
        if let Some(why) = source_refusal(&claim, &tree) {
            refused.push((claim.to, claim.line, why));
            continue;
        }
        *per_line.entry(claim.line).or_default() += 1;
        moved.insert(
            claim.to.key(),
            format!(" (moved: was {})", shown(&claim.from)),
        );
    }
    for line in &lines {
        let n = per_line.get(&line.line).copied().unwrap_or_default();
        let out = found
            .left_out
            .get(&line.line)
            .map_or_else(String::new, |&m| {
                format!(", and covers {m} more the default filter leaves out, which no run judges")
            });
        say(&format!(
            "falsify: Moved: {} moves {}{out}",
            line.line,
            counted(n, "Rust test")
        ));
    }
    for (test, line, why) in refused {
        say(&format!(
            "falsify: Moved: {line} doesn't apply to {} ({why}), so it is judged",
            shown(&test)
        ));
    }
    Ok(moved)
}

fn say_moved(moved: &[RustTest], moved_from: &BTreeMap<String, String>) {
    let mut by_target: BTreeMap<&str, usize> = BTreeMap::new();
    for t in moved {
        *by_target.entry(&t.target).or_default() += 1;
    }
    for (target, n) in by_target {
        let from = moved_from.get(target).map_or("", String::as_str);
        say(&format!(
            "falsify: {target} is {from} moved unchanged: {} the base has, not new",
            counted(n, "Rust test")
        ));
    }
}

fn keys_of(tests: &[RustTest]) -> Vec<String> {
    tests.iter().map(RustTest::key).collect()
}

/// The new tests of a branch that can be judged by name, and which of them a control judges.
struct Candidates<'a> {
    added: &'a [RustTest],
    at_base: &'a BTreeSet<String>,
    counts: BTreeMap<String, usize>,
    runnable: Vec<RustTest>,
    runnable_keys: BTreeSet<String>,
    /// The tests a control names, which its breaks judge rather than the mutants.
    by_controls: BTreeSet<String>,
}

impl<'a> Candidates<'a> {
    fn of(
        added: &'a [RustTest],
        breaks: &[breaks::RustBreak],
        at_base: &'a BTreeSet<String>,
    ) -> Self {
        // A crate's library and binaries share a target, so a new test named as one the base already
        // has there would be credited with the old test's failures.
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for t in added {
            *counts.entry(t.key()).or_default() += 1;
        }
        let shared = |t: &RustTest| counts.get(&t.key()).copied().unwrap_or_default() > 1;
        let runnable: Vec<RustTest> = added
            .iter()
            .filter(|t| unrunnable(t, at_base, &shared).is_none())
            .cloned()
            .collect();
        let runnable_keys: BTreeSet<String> = runnable.iter().map(RustTest::key).collect();
        let by_controls: BTreeSet<String> = breaks
            .iter()
            .flat_map(|b| &b.tests)
            .map(RustTest::key)
            .filter(|k| runnable_keys.contains(k))
            .collect();
        Self {
            added,
            at_base,
            counts,
            runnable,
            runnable_keys,
            by_controls,
        }
    }

    fn shared(&self, test: &RustTest) -> bool {
        self.counts.get(&test.key()).copied().unwrap_or_default() > 1
    }

    fn unrunnable(&self, test: &RustTest) -> Option<&'static str> {
        unrunnable(test, self.at_base, &|t| self.shared(t))
    }

    /// The judgement of a branch that changes no Rust source and has no control to run.
    fn unchanged(&self) -> Judgement {
        Judgement {
            verdicts: self
                .added
                .iter()
                .map(|t| match self.unrunnable(t) {
                    Some(why) => to_rename(t, why),
                    None => invalid(t, "no Rust source changed"),
                })
                .collect(),
            ..Judgement::default()
        }
    }
}

/// The breaks of the controls, checked before any test runs, so a break falsify refuses costs no
/// run.
fn check_breaks<'a>(
    runner: &Runner,
    report: &Value,
    sources: &BTreeMap<String, String>,
    breaks: &'a [breaks::RustBreak],
    candidates: &Candidates<'_>,
) -> Result<Vec<breaks::Checked<'a>>, Unjudged> {
    if candidates.by_controls.is_empty() {
        return Ok(Vec::new());
    }
    let checkout = breaks::Checkout {
        dir: &runner.dir,
        env: &runner.env,
    };
    let answers = breaks::ByBuild { runner, report };
    breaks::check(
        checkout,
        &answers,
        sources,
        breaks,
        &candidates.runnable_keys,
    )
}

/// The keys of the `tests` that `holds` of.
fn keys_where(tests: &[RustTest], holds: &dyn Fn(&RustTest) -> bool) -> BTreeSet<String> {
    tests
        .iter()
        .filter(|t| holds(t))
        .map(RustTest::key)
        .collect()
}

/// What the branch changes in Rust source, with renames followed.
fn rust_diff(branch: &Branch, dir: &Path) -> Result<String, Unjudged> {
    let range = [branch.base.as_str(), branch.head.as_str()];
    git(
        &["diff", "-M", range[0], range[1], "--", "*.rs"],
        dir,
        &branch.env,
    )
}

/// The mutants of the Rust `diff` changes, as cargo-mutants lists them.
fn list_mutants(runner: &Runner, branch: &Branch, diff: &str) -> Result<Vec<Mutant>, Unjudged> {
    if diff.is_empty() {
        return Ok(Vec::new());
    }
    let diff_file = runner.dir.join("falsify-rust.diff");
    fs::write(&diff_file, diff)?;
    let selection = ["--workspace", "--diff", "--in-diff"].map(OsStr::new);
    let selection = [&selection[..], &[diff_file.as_os_str()]].concat();
    runner.list_mutants(&selection).map_err(|why| {
        Unjudged::Refused(format!(
            "falsify: `cargo-mutants mutants --list` failed ({why}), so the new Rust tests \
             can't be judged. Run it in the repository to see why; if cargo-mutants is \
             missing, install it: {}",
            install_command(&branch.rail_root, "cargo-mutants")
        ))
    })
}

/// Each Rust file of the tree at `dir`, read before any break or mutant is applied: where a
/// failure points is judged against the source as the branch has it.
fn read_sources(dir: &Path, branch: &Branch) -> Result<BTreeMap<String, String>, Unjudged> {
    let mut sources = BTreeMap::new();
    for file in git(&["ls-files", "--", "crates/*.rs"], dir, &branch.env)?.lines() {
        if !file.is_empty() {
            sources.insert(file.to_owned(), fs::read_to_string(dir.join(file))?);
        }
    }
    Ok(sources)
}

/// What the Rust runs build: the crates `runnable`'s crates need, or the whole workspace. With
/// `judging` it first installs the node dependencies, and writes the protocol's shadow when a
/// crate of that build names it in `sources`: at HEAD and before any break or mutant, which change
/// only tracked Rust, so every run sees the same install and the same shadow.
fn scope_for(
    runner: &Runner,
    report: &Value,
    runnable: &[RustTest],
    sources: &BTreeMap<String, String>,
    judging: bool,
) -> Result<Scope, Unjudged> {
    if !judging {
        return Ok(Scope::Workspace);
    }
    runner.install_node()?;
    let metadata = runner.metadata()?;
    let scope_of_owners = packages_of(report, runnable)
        .map_err(|e| e.to_string())
        .and_then(|owners| {
            let metadata = metadata.as_ref().map_err(Clone::clone)?;
            scope_of(metadata, &owners).map_err(|e| e.to_string())
        });
    let scope = match scope_of_owners {
        Ok(Scope::Packages(names)) => {
            say(&format!(
                "falsify: the Rust runs build only the crates the new tests' crates need: {}",
                names.join(", ")
            ));
            Scope::Packages(names)
        }
        Ok(Scope::Workspace) => {
            say(
                "falsify: the Rust runs build the whole workspace, every crate of which the new \
                 tests' crates need",
            );
            Scope::Workspace
        }
        Err(why) => {
            say(&format!(
                "falsify: the Rust runs build the whole workspace, as the crates the new tests \
                 need can't be told: {why}"
            ));
            Scope::Workspace
        }
    };
    let root = runner.dir.canonicalize()?.to_string_lossy().into_owned();
    if scope_names_shadow(&scope, (metadata.as_ref().ok(), &root), sources) {
        runner.write_shadow()?;
    }
    Ok(scope)
}

/// The runs without a mutant that left processes running with no test ended to explain it.
struct Leaks<'a> {
    targets: &'a BTreeMap<String, String>,
    found: Vec<String>,
}

impl Leaks<'_> {
    /// A run without a mutant that leaves processes running shows a test's own leak, which fails
    /// falsify, as it would any run around it; unless a test of it was ended at a time limit, since
    /// that test died before it could stop what it started, and it is judged invalid already.
    fn judge(&mut self, tried: &Ran, tests: &[RustTest], which: &str) {
        match leftover_verdict(tried, tests, which, self.targets) {
            None => {}
            Some(Leftover::Excused(what)) => say(&format!(
                "falsify: {what}, stopped with it, after a test was ended at its time limit"
            )),
            Some(Leftover::Leaked(what)) => self.found.push(what),
        }
    }
}

/// The run of the new tests without a mutant, which every verdict compares against.
struct Unmutated {
    ran: Ran,
    started: Instant,
    /// How long the run the verdicts compare against took, build included.
    took: Duration,
    scope: Scope,
    /// The tests that passed built with the whole workspace, when the narrower build failed one.
    passed_wide: Option<BTreeSet<String>>,
    events: Vec<TestEvent>,
    alone: Box<dyn Fn(&RustTest) -> bool>,
    ran_out: BTreeSet<String>,
}

impl Unmutated {
    fn passed(&self, test: &RustTest) -> bool {
        (self.alone)(test)
            && self
                .passed_wide
                .as_ref()
                .is_none_or(|wide| wide.contains(&test.key()))
    }

    fn passing(&self, tests: &[RustTest]) -> Vec<RustTest> {
        tests.iter().filter(|t| self.passed(t)).cloned().collect()
    }

    /// Says how the run went, and why each test that failed it did.
    fn report(&self, runnable: &[RustTest], passing: usize, judging: bool) {
        if judging {
            say(&format!(
                "falsify: {} run unmutated in {} s, {} passing",
                counted(runnable.len(), "new Rust test"),
                self.started.elapsed().as_secs_f64().round(),
                passing
            ));
        }
        let had = RunHad::Unmutated {
            judging,
            narrowed: self.passed_wide.is_some(),
        };
        if let Some(why) = unreached(&self.ran, &self.events, had) {
            say(&why);
        }
        // Nothing else keeps a run's output, so a test that fails without a mutant says why here.
        for t in runnable.iter().filter(|t| !(self.alone)(t)) {
            let printed = self
                .events
                .iter()
                .filter(|e| e.test == t.key() && !e.stdout.is_empty())
                .map(|e| e.stdout.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if !printed.is_empty() {
                say(&format!(
                    "falsify: {} › {} fails unmutated; the end of what it printed:\n{}",
                    t.target,
                    t.path,
                    indented_tail(&printed)
                ));
            }
        }
    }
}

/// Which run of the new Rust tests a result came from.
#[derive(Clone, Copy)]
enum RunHad<'a> {
    /// The unmutated run: whether it judged the tests at all, and whether the run its result came
    /// from built only the crates they need, though a run with the whole workspace followed it.
    Unmutated { judging: bool, narrowed: bool },
    /// A run under the mutant named.
    Mutated(&'a str),
    /// The rerun of the tests that failed under the mutant named, with it undone.
    Undone(&'a str),
}

/// What to say of a run of the new Rust tests when it ended non-zero with no test result: how it
/// ended, and the end of what it said on stderr, where capped and the rail that starts it say why
/// they stopped. A run that never started is judged like one whose tests all failed, or under a
/// mutant like one that killed none, and nothing else tells the two apart. `None` when there was
/// no run, for a run that passed or gave a result, whose output is told of its test, for one
/// stopped at its time cap, which its verdict says, and for a mutant cargo couldn't compile:
/// cargo-mutants lists many, and each kills no test because it builds none.
fn unreached(ran: &Ran, events: &[TestEvent], had: RunHad<'_>) -> Option<String> {
    let unbuilt = matches!(had, RunHad::Mutated(_))
        && ran
            .err
            .lines()
            .any(|l| l.starts_with("error: could not compile "));
    if matches!(had, RunHad::Unmutated { judging: false, .. })
        || unbuilt
        || ran.exit == Some(0)
        || ran.timed_out
        || !events.is_empty()
    {
        return None;
    }
    let how = ran.exit.map_or_else(
        || "was ended by a signal".to_owned(),
        |code| format!("exited {code}"),
    );
    let which = match had {
        RunHad::Unmutated {
            narrowed: false, ..
        } => "the unmutated run of the new Rust tests".to_owned(),
        RunHad::Unmutated { narrowed: true, .. } => {
            "the unmutated run of the new Rust tests, built with only the crates they need,"
                .to_owned()
        }
        RunHad::Mutated(mutant) => format!("the run of the new Rust tests under mutant `{mutant}`"),
        RunHad::Undone(mutant) => {
            format!("the rerun of the new Rust tests with mutant `{mutant}` undone")
        }
    };
    Some(format!(
        "falsify: {which} gave no test result: it {how}, and the end of what it said was:\n{}",
        indented_tail(&without_capped_report(&ran.err))
    ))
}

/// Runs `runnable` without a mutant, in `scope` or, when a test passes only built with the whole
/// workspace, in that. Every verdict compares two builds of one scope, and a test the narrower
/// build fails isn't judged by it: a crate unified with fewer features there than in the gate's
/// build. A test that doesn't pass in the workspace's build either, such as one ignored outside a
/// sandbox, keeps the narrower build, and then a test is judged only if it passed in both builds.
fn run_unmutated(
    runner: &Runner,
    runnable: &[RustTest],
    (scope, judging): (Scope, bool),
    targets: &BTreeMap<String, String>,
    limits: &Limits,
    leaks: &mut Leaks<'_>,
) -> Result<Unmutated, Unjudged> {
    let started = Instant::now();
    let mut scope = scope;
    let mut ran = if judging {
        runner.run_tests(&scope, &nextest_filter(runnable), limits)?
    } else {
        Ran::default()
    };
    let mut took = started.elapsed();
    leaks.judge(&ran, runnable, "unmutated");
    let mut passed_wide: Option<BTreeSet<String>> = None;
    if matches!(scope, Scope::Packages(_)) {
        let narrow = passing(&test_events(&ran.out, targets));
        if !runnable.iter().all(&narrow) {
            let whole_start = Instant::now();
            let whole = runner.run_tests(&Scope::Workspace, &nextest_filter(runnable), limits)?;
            let whole_took = whole_start.elapsed();
            leaks.judge(&whole, runnable, "unmutated");
            let wide = passing(&test_events(&whole.out, targets));
            if runnable.iter().any(|t| wide(t) && !narrow(t)) {
                say(
                    "falsify: a new Rust test passed unmutated only built with the whole \
                     workspace, so the Rust runs build the whole workspace",
                );
                scope = Scope::Workspace;
                ran = whole;
                took = whole_took;
            } else {
                say(
                    "falsify: the new Rust tests that didn't pass unmutated built with only the \
                     crates they need didn't pass built with the whole workspace either",
                );
                passed_wide = Some(
                    runnable
                        .iter()
                        .filter(|t| wide(t))
                        .map(RustTest::key)
                        .collect(),
                );
            }
        }
    }
    let events = test_events(&ran.out, targets);
    let ran_out = events
        .iter()
        .filter(|e| e.timed_out())
        .map(|e| e.test.clone())
        .collect();
    let alone = Box::new(passing(&events));
    Ok(Unmutated {
        ran,
        started,
        took,
        scope,
        passed_wide,
        events,
        alone,
        ran_out,
    })
}

/// The limit on each run under a mutant, in ms, and the limits it gives each of `passing_tests`.
fn mutant_limits(
    runner: &Runner,
    unmutated: &Unmutated,
    passing_tests: &[RustTest],
) -> (u64, Limits) {
    let took: BTreeMap<&str, Duration> = unmutated
        .events
        .iter()
        .filter(|e| e.event == "ok")
        .filter_map(|e| Some((e.test.as_str(), e.exec_time?)))
        .collect();
    let run_ms = if runner.timeout_set {
        runner.timeout_ms
    } else {
        mutant_run_ms(runner.timeout_ms, unmutated.took)
    };
    let limits = Limits::under_mutants(
        run_ms,
        &passing_tests
            .iter()
            .map(|t| (t.clone(), took.get(t.key().as_str()).copied()))
            .collect::<Vec<_>>(),
        false,
    );
    (run_ms, limits)
}

/// What the mutants' runs came to.
struct Mutated {
    /// Each test a mutant killed, by key, with the mutant's index in the cut and its name.
    killed_by: BTreeMap<String, (usize, String)>,
    /// The tests the mutants ran against: those that passed unmutated and are theirs to judge.
    against: BTreeSet<String>,
    facts: Facts,
}

/// What one mutant's runs did.
struct Attempt {
    applied: bool,
    /// The tests that failed on an assertion twice under it.
    confirmed: Vec<RustTest>,
    out_of_time: bool,
    out_of_memory: bool,
    built: Option<String>,
}

/// What the runs under a mutant need.
struct MutantRuns<'a> {
    runner: &'a Runner,
    scope: &'a Scope,
    limits: &'a Limits,
    targets: &'a BTreeMap<String, String>,
    test_code: &'a TestCode,
    /// The mutants the run tries, of which it runs its shard's share.
    cuts: &'a Cuts<'a>,
    shard: Option<Shard>,
    /// How many mutants the listing has.
    listed: usize,
    diff_empty: bool,
    /// The limit on each run under a mutant, in ms.
    run_ms: u64,
    max_mutants: usize,
    deadline: Duration,
    elapsed: &'a dyn Fn() -> Duration,
}

impl MutantRuns<'_> {
    /// Runs the mutants against `pending` in turn, until none is left or the run has to stop.
    fn run(
        &self,
        mut pending: Vec<RustTest>,
        leaks: &mut Leaks<'_>,
    ) -> Result<(Mutated, Judgement), Unjudged> {
        let mut judged = Judgement {
            total: self.listed,
            mutant_run_ms: self.run_ms,
            ..Judgement::default()
        };
        let judgement = &mut judged;
        let against = keys_where(&pending, &|_| true);
        let mut killed_by: BTreeMap<String, (usize, String)> = BTreeMap::new();
        let mut past_deadline = false;
        let mut tried = 0;
        for cut in &self.cuts.share(self.shard) {
            let mutant = cut.mutant;
            if pending.is_empty() {
                break;
            }
            if (self.elapsed)() >= self.deadline {
                past_deadline = true;
                say(&format!(
                    "falsify: the Rust half's {} deadline passed after {} of {}, with {} unkilled",
                    span(self.deadline),
                    tried,
                    counted(self.listed, "mutant"),
                    counted(pending.len(), "new Rust test")
                ));
                break;
            }
            tried = cut.place + 1;
            let against = pending.len();
            let start = Instant::now();
            let attempt = self.attempt(mutant, &pending, judgement)?;
            if !attempt.applied {
                judgement.unapplied.push(mutant.name.clone());
            }
            if attempt.out_of_time {
                judgement.timed_out.push(mutant.name.clone());
            }
            if attempt.out_of_memory {
                judgement.memory_killed.push(mutant.name.clone());
            }
            if !attempt.confirmed.is_empty() {
                // And once with the mutant undone: a test that fails without it too, from state an
                // earlier run left behind, failed for some other reason than the mutant.
                let confirmed = &attempt.confirmed;
                let recheck =
                    self.runner
                        .run_tests(self.scope, &nextest_filter(confirmed), self.limits)?;
                leaks.judge(&recheck, confirmed, "recheck");
                let rechecked = test_events(&recheck.out, self.targets);
                if let Some(why) = unreached(&recheck, &rechecked, RunHad::Undone(&mutant.name)) {
                    say(&why);
                }
                let passes_again = passing(&rechecked);
                for t in confirmed.iter().filter(|t| passes_again(t)) {
                    killed_by.insert(t.key(), (cut.index, mutant.name.clone()));
                }
                pending.retain(|t| !killed_by.contains_key(&t.key()));
            }
            if attempt.applied {
                let killed = against - pending.len();
                self.say_mutant(cut, &attempt, (judgement.ran, against, killed), start);
            }
        }
        // The serial run would have found these as it went.
        let unapplied = self
            .cuts
            .unapplied
            .iter()
            .filter(|(place, _)| *place < tried);
        judgement
            .unapplied
            .splice(0..0, unapplied.map(|(_, m)| m.name.clone()));
        let facts = Facts {
            diff_empty: self.diff_empty,
            listed: self.listed,
            rest: self.cuts.rest,
            max_mutants: self.max_mutants,
            tried,
            past_deadline,
            deadline_ms: u64::try_from(self.deadline.as_millis()).unwrap_or(u64::MAX),
            timed_out: judgement.timed_out.clone(),
            run_ms: self.run_ms,
        };
        let mutated = Mutated {
            killed_by,
            against,
            facts,
        };
        Ok((mutated, judged))
    }

    fn say_mutant(
        &self,
        cut: &Cut<'_>,
        attempt: &Attempt,
        (ran, against, killed): (usize, usize, usize),
        start: Instant,
    ) {
        let stopped = [
            (attempt.out_of_time, " (timed out)"),
            (attempt.out_of_memory, " (memory-killed)"),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, what)| *what)
        .collect::<String>();
        let built = attempt
            .built
            .as_ref()
            .map_or_else(String::new, |took| format!(", built in {took}"));
        say(&format!(
            "falsify: mutant {ran} of at most {} ({} listed{}), against {}, killed {killed} \
             in {} s{built}{stopped}: {}",
            self.max_mutants,
            self.listed,
            if self.shard.is_some() {
                format!(", {} of the cut", cut.index + 1)
            } else {
                String::new()
            },
            counted(against, "test"),
            start.elapsed().as_secs_f64().round(),
            cut.mutant.name
        ));
    }

    /// Applies `mutant`, runs `pending` under it and the tests that failed again, and undoes it.
    fn attempt(
        &self,
        mutant: &Mutant,
        pending: &[RustTest],
        judgement: &mut Judgement,
    ) -> Result<Attempt, Unjudged> {
        let original = unmutate(&mutant.patch, &mutant.file);
        let mut out_of_time = false;
        let mut out_of_memory = false;
        let mut built = None;
        let mut failed_under = |tests: &[RustTest]| -> Result<Vec<RustTest>, Unjudged> {
            let tried = self
                .runner
                .run_tests(self.scope, &nextest_filter(tests), self.limits)?;
            let events = test_events(&tried.out, self.targets);
            if let Some(why) = unreached(&tried, &events, RunHad::Mutated(&mutant.name)) {
                say(&why);
            }
            built = built.take().or(tried.built_in);
            out_of_time |= tried.timed_out;
            out_of_memory |= tried.memory_killed;
            let failed: BTreeSet<String> = events
                .iter()
                .filter(|r| failed_on_assertion(r, |f, l| self.test_code.holds(&original, f, l)))
                .map(|r| r.test.clone())
                .collect();
            Ok(tests
                .iter()
                .filter(|t| failed.contains(&t.key()))
                .cloned()
                .collect())
        };
        let mut confirmed = Vec::new();
        let applied = self.runner.with_mutant(mutant, || {
            judgement.ran += 1;
            let candidates = failed_under(pending)?;
            // Run once more, so a test that fails now and then isn't credited to whichever mutant
            // it happened to fail under.
            if !candidates.is_empty() {
                confirmed = failed_under(&candidates)?;
            }
            Ok(())
        })?;
        Ok(Attempt {
            applied,
            confirmed,
            out_of_time,
            out_of_memory,
            built,
        })
    }
}

/// What each new test's verdict is judged from.
struct Judged<'a> {
    candidates: &'a Candidates<'a>,
    unmutated: &'a Unmutated,
    held: &'a breaks::Held,
    killed_by: &'a BTreeMap<String, (usize, String)>,
    port: &'a BTreeMap<String, String>,
    moved: &'a BTreeMap<String, String>,
    /// The ported and moved tests that passed unmutated.
    passed_alone: &'a BTreeSet<String>,
    facts: &'a Facts,
    /// The unmutated run's limit, in seconds.
    timeout: String,
}

impl Judged<'_> {
    fn verdict(&self, t: &RustTest) -> Verdict {
        if let Some(why) = self.candidates.unrunnable(t) {
            return to_rename(t, why);
        }
        if let Some((_, by)) = self.killed_by.get(&t.key()) {
            return Verdict {
                test: t.clone(),
                outcome: Outcome::Killed,
                note: format!(" (by {by})"),
                rename: false,
            };
        }
        let key = t.key();
        if self.passed_alone.contains(&key) {
            let settled = (self.port.get(&key).map(|n| (Outcome::Ported, n)))
                .or_else(|| self.moved.get(&key).map(|n| (Outcome::Moved, n)));
            if let Some((outcome, note)) = settled {
                return Verdict {
                    test: t.clone(),
                    outcome,
                    note: note.clone(),
                    rename: false,
                };
            }
        }
        if let Some(why) = self.held.unheld.get(&key) {
            return unheld(t, why);
        }
        self.unjudged(t)
    }

    /// The verdict of a test no mutant killed, and no control or port settled.
    fn unjudged(&self, t: &RustTest) -> Verdict {
        let key = t.key();
        let unmutated = self.unmutated;
        let passed_alone = (unmutated.alone)(t);
        let by_control = self.candidates.by_controls.contains(&key);
        let why = if unmutated.ran.timed_out && !passed_alone {
            format!("the unmutated run timed out after {} s", self.timeout)
        } else if unmutated.ran.memory_killed && !passed_alone {
            "a test process was killed at the memory cap unmutated".to_owned()
        } else if unmutated.ran_out.contains(key.as_str()) {
            format!("ran past its {} limit unmutated", span(TEST_LIMIT_MOST))
        } else if !passed_alone {
            "fails or doesn't run unmutated".to_owned()
        } else if unmutated
            .passed_wide
            .as_ref()
            .is_some_and(|wide| !wide.contains(&key))
        {
            "passed unmutated built with only the crates it needs, but not built with the \
             whole workspace"
                .to_owned()
        } else if by_control {
            return match self.held.held.get(&key) {
                Some(by) => Verdict {
                    test: t.clone(),
                    outcome: Outcome::Controlled,
                    note: format!(
                        " (by the break{} in {})",
                        if by.len() == 1 { "" } else { "s" },
                        by.join(", ")
                    ),
                    rename: false,
                },
                None => unheld(t, "none of its breaks ran"),
            };
        } else if self.facts.diff_empty {
            "no Rust source changed".to_owned()
        } else if self.facts.listed == 0
            && !self.port.contains_key(&key)
            && !self.moved.contains_key(&key)
        {
            "the change has no code to mutate".to_owned()
        } else {
            self.facts.unkilled()
        };
        if by_control {
            return unheld(t, &why);
        }
        invalid(t, &why)
    }
}

/// The cut of `mutants`, when some test is theirs to judge. Found before anything builds, as the
/// check leaves each file as it was, its modified time too.
fn cut_for<'a>(
    runner: &Runner,
    mutants: &'a [Mutant],
    max_mutants: usize,
    judged: bool,
) -> Result<Cuts<'a>, Unjudged> {
    if !judged {
        return Ok(Cuts::default());
    }
    Cuts::of(mutants, max_mutants, &mut |m| runner.applies(m))
}

/// What a shard needs to sort its verdicts of the tests the mutants judge.
struct Spread<'a> {
    by_controls: &'a BTreeSet<String>,
    killed_by: &'a BTreeMap<String, (usize, String)>,
    /// The tests that passed unmutated and went to the mutants.
    pending: &'a BTreeSet<String>,
}

impl Spread<'_> {
    /// What this shard's mutants came to for the test `verdict` judges.
    fn here(&self, verdict: &Verdict) -> Here {
        let key = verdict.test.key();
        if let Some((index, by)) = self.killed_by.get(&key) {
            Here::Killed {
                index: *index,
                by: by.clone(),
            }
        } else if matches!(verdict.outcome, Outcome::Ported | Outcome::Moved) {
            Here::Settled
        } else if self.pending.contains(&key) {
            Here::Survived
        } else {
            Here::NotRun {
                why: verdict.note.clone(),
            }
        }
    }

    /// Puts `verdicts` into `judgement`: all of them without a shard. With one, as
    /// [`Spread::sort`] has it, with what the shard's mutants came to and its share of the cut.
    fn settle(
        &self,
        shard: Option<Shard>,
        (verdicts, facts, cuts): (Vec<Verdict>, &Facts, &Cuts<'_>),
        judgement: &mut Judgement,
    ) {
        let Some(shard) = shard else {
            judgement.verdicts = verdicts;
            return;
        };
        let records = self.sort(shard, verdicts, judgement);
        judgement.mutants = Some(MutantShare {
            records,
            facts: facts.clone(),
        });
        judgement.assignment = Some(Assignment::of_lines(cuts.lines(shard.count)));
    }

    /// Puts `shard`'s `verdicts` into `judgement`, and returns what its mutants came to for each
    /// test they judge. A test its breaks judge keeps its verdict. One the mutants judge is shard
    /// 1's, which keeps the verdicts the mutants don't decide, as a port's or a failure
    /// unmutated; the shards' mutants together decide the rest, killed or not, in gather, which
    /// credits a kill to the cut's first mutant to make it. Another shard keeps none of them.
    fn sort(
        &self,
        shard: Shard,
        verdicts: Vec<Verdict>,
        judgement: &mut Judgement,
    ) -> BTreeMap<String, Here> {
        let mut records = BTreeMap::new();
        for verdict in verdicts {
            let key = verdict.test.key();
            if self.by_controls.contains(&key) {
                judgement.verdicts.push(verdict);
                continue;
            }
            let here = self.here(&verdict);
            let by_mutants = matches!(here, Here::Survived | Here::Killed { .. });
            records.insert(key, here);
            if !shard.is_first() {
                continue;
            }
            if by_mutants {
                judgement.deferred.push(verdict.test);
            } else {
                judgement.verdicts.push(verdict);
            }
        }
        records
    }
}

/// Judges each new test in the worktree at HEAD. One a Rust control names is judged by its
/// breaks (`breaks`): CONTROLLED when every one held, else INVALID. Every other test is judged by
/// the mutants of the code the branch changed: KILLED by the first mutant it fails on with a panic
/// of its own, else INVALID. Each mutant is applied, proved to have changed its file, run against
/// the tests not yet killed, and undone, and the run starts no more once every test is killed,
/// `max_mutants` have run, or `elapsed` reaches `deadline`, which the breaks, run first, count
/// against too.
fn mutate(
    runner: &Runner,
    branch: &Branch,
    report: &Value,
    (added, breaks, moved): (&[RustTest], &[breaks::RustBreak], &BTreeMap<String, String>),
    at_base: &BTreeSet<String>,
    (max_mutants, deadline, elapsed): (usize, Duration, &dyn Fn() -> Duration),
) -> Result<Judgement, Unjudged> {
    let dir = &runner.dir;
    let candidates = Candidates::of(added, breaks, at_base);
    let diff = rust_diff(branch, dir)?;
    if diff.is_empty() && candidates.by_controls.is_empty() {
        return Ok(candidates.unchanged());
    }
    let mutants = list_mutants(runner, branch, &diff)?;
    let targets = libtest_targets(report).map_err(|e| Unjudged::Refused(e.to_string()))?;
    let sources = read_sources(dir, branch)?;
    let test_code = TestCode::new(&sources);
    let checked = check_breaks(runner, report, &sources, breaks, &candidates)?;
    let mut held = breaks::Held::of(&checked);
    let breaks_run = (candidates.by_controls.iter()).any(|k| !held.unheld.contains_key(k));
    let port = ported(runner, branch, added)?;
    let alone = |t: &RustTest| port.contains_key(&t.key()) || moved.contains_key(&t.key());
    let runnable = &candidates.runnable;
    // A ported or moved test is judged by its unmutated run alone, so a branch that only ports or
    // moves tests runs them too.
    let judging =
        !runnable.is_empty() && (!mutants.is_empty() || breaks_run || runnable.iter().any(alone));
    let by_mutants = |t: &RustTest| !candidates.by_controls.contains(&t.key()) && !alone(t);
    let cuts = cut_for(
        runner,
        &mutants,
        max_mutants,
        runnable.iter().any(by_mutants),
    )?;
    let scope = scope_for(runner, report, runnable, &sources, judging)?;
    let unmutated_limits = Limits::unmutated(runner.timeout_ms.saturating_mul(UNMUTATED_RUN_SCALE));
    let mut leaks = Leaks {
        targets: &targets,
        found: Vec::new(),
    };
    let unmutated = run_unmutated(
        runner,
        runnable,
        (scope, judging),
        &targets,
        &unmutated_limits,
        &mut leaks,
    )?;
    let passing_tests = unmutated.passing(runnable);
    let passed_alone = keys_where(&passing_tests, &alone);
    unmutated.report(runnable, passing_tests.len(), judging);
    let (run_ms, limits) = mutant_limits(runner, &unmutated, &passing_tests);
    if judging {
        breaks::run_breaks(
            &breaks::BreakRuns {
                runner,
                scope: &unmutated.scope,
                limits: &limits,
                targets: &targets,
                test_code: &test_code,
            },
            &checked,
            &|t| unmutated.passed(t),
            (deadline, elapsed),
            &mut |tried, tests, which| leaks.judge(tried, tests, which),
            &mut held,
        )?;
    }
    let pending: Vec<RustTest> = passing_tests.into_iter().filter(by_mutants).collect();
    let (mutated, mut judgement) = MutantRuns {
        runner,
        scope: &unmutated.scope,
        limits: &limits,
        targets: &targets,
        test_code: &test_code,
        cuts: &cuts,
        shard: branch.shard,
        listed: mutants.len(),
        diff_empty: diff.is_empty(),
        run_ms,
        max_mutants,
        deadline,
        elapsed,
    }
    .run(pending, &mut leaks)?;
    let judged = Judged {
        candidates: &candidates,
        unmutated: &unmutated,
        held: &held,
        killed_by: &mutated.killed_by,
        port: &port,
        moved,
        passed_alone: &passed_alone,
        facts: &mutated.facts,
        timeout: seconds(unmutated_limits.run_ms),
    };
    let verdicts = added.iter().map(|t| judged.verdict(t)).collect();
    Spread {
        by_controls: &candidates.by_controls,
        killed_by: &mutated.killed_by,
        pending: &mutated.against,
    }
    .settle(
        branch.shard,
        (verdicts, &mutated.facts, &cuts),
        &mut judgement,
    );
    judgement.leaked = leaks.found;
    Ok(judgement)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::PRINTED_LINE_MAX;

    #[test]
    fn gives_the_exit_code_of_a_git_that_couldn_t_run_beside_what_it_said() {
        let said = git_said(
            &["--git-dir=/nonexistent/falsify", "rev-parse", "HEAD"],
            Path::new("/"),
            &Env::new(),
        )
        .unwrap();
        assert!(
            matches!(&said, Err((Some(128), why)) if why.starts_with("fatal: not a git repository")),
            "{said:?}"
        );
    }

    #[test]
    fn says_how_a_run_that_gave_no_test_result_ended_and_the_end_of_what_it_said() {
        let ran = |exit, err: &str| Ran {
            exit,
            err: err.to_owned(),
            ..Ran::default()
        };
        let err = "capped: peak 1 MiB of 6.0 GiB\nscripts/xtask.sh: couldn't make /t/lock\n";
        let judged = RunHad::Unmutated {
            judging: true,
            narrowed: false,
        };
        let said = |which: &str, how: &str, tail: &str| {
            Some(format!(
                "falsify: {which} gave no test result: it {how}, and the end of what it said \
                 was:\n{tail}"
            ))
        };
        let narrowed = RunHad::Unmutated {
            judging: true,
            narrowed: true,
        };
        // A name, not a place: a failure whose report names a place in product code isn't the
        // test's own.
        let mutant = "replace b -> u8 with 0";
        let unmutated = "the unmutated run of the new Rust tests";
        let lock = "  scripts/xtask.sh: couldn't make /t/lock";
        // A mutant cargo can't compile, which kills no test; the same with the mutant undone
        // would be a break of the tree's own.
        let unbuilt = "error[E0308]: mismatched types\n\
                       error: could not compile `x` (lib) due to 1 previous error\n";
        assert_eq!(
            [
                unreached(&ran(Some(1), err), &[], judged),
                unreached(&ran(None, ""), &[], judged),
                unreached(&ran(Some(101), err), &[], narrowed),
                unreached(&ran(Some(1), err), &[], RunHad::Mutated(mutant)),
                unreached(&ran(None, err), &[], RunHad::Undone(mutant)),
                unreached(&ran(Some(101), unbuilt), &[], RunHad::Undone(mutant)),
            ],
            [
                said(unmutated, "exited 1", lock),
                said(unmutated, "was ended by a signal", "  (nothing)"),
                said(
                    "the unmutated run of the new Rust tests, built with only the crates they \
                     need,",
                    "exited 101",
                    lock
                ),
                said(
                    &format!("the run of the new Rust tests under mutant `{mutant}`"),
                    "exited 1",
                    lock
                ),
                said(
                    &format!("the rerun of the new Rust tests with mutant `{mutant}` undone"),
                    "was ended by a signal",
                    lock
                ),
                said(
                    &format!("the rerun of the new Rust tests with mutant `{mutant}` undone"),
                    "exited 101",
                    "  error[E0308]: mismatched types\n  error: could not compile `x` (lib) due to 1 \
                     previous error"
                ),
            ]
        );
        // No run, a run that passed or gave a result, whose output is told of its test, one
        // stopped at its time cap, which its verdict says, and a mutant that doesn't build say
        // nothing of the kind.
        let targets = BTreeMap::from([("bazhen-x::bazhen_x".to_owned(), "bazhen-x".to_owned())]);
        let started = test_events(
            r#"{"type":"test","event":"started","name":"bazhen-x::bazhen_x$tests::t"}"#,
            &targets,
        );
        let unjudged = RunHad::Unmutated {
            judging: false,
            narrowed: false,
        };
        let capped = || Ran {
            timed_out: true,
            ..ran(None, err)
        };
        let mutated = RunHad::Mutated(mutant);
        assert_eq!(
            [
                unreached(&Ran::default(), &[], unjudged),
                unreached(&ran(Some(0), err), &[], judged),
                unreached(&ran(Some(100), err), &started, judged),
                unreached(&capped(), &[], judged),
                unreached(&ran(Some(0), err), &[], mutated),
                unreached(&ran(Some(100), err), &started, mutated),
                unreached(&capped(), &[], mutated),
                unreached(&ran(Some(101), unbuilt), &[], mutated),
            ],
            [None, None, None, None, None, None, None, None]
        );
    }

    #[test]
    fn reads_what_capped_says_its_command_left_running() {
        let report = |line: &str| left_running(&format!("capped: peak 1 MiB of 8.0 GiB\n{line}\n"));
        assert_eq!(
            [
                report("capped: stopped 2 process(es) its command left running"),
                report("capped: stopped 3 process(es) its command left running: tmux ×2, sleep ×1"),
                report("capped: stopped at the 5 min time cap"),
            ],
            [
                Some("2 process(es)".to_owned()),
                Some("tmux ×2, sleep ×1".to_owned()),
                None
            ]
        );
    }

    #[test]
    fn excuses_what_a_run_left_only_when_a_test_was_ended_at_its_time_limit() {
        let tests = [RustTest {
            target: "bazhen-x".to_owned(),
            path: "tests::slow".to_owned(),
        }];
        let targets = BTreeMap::from([("bazhen-x::bazhen_x".to_owned(), "bazhen-x".to_owned())]);
        let ran = |timed_out: bool, left: Option<&str>, out: &str| Ran {
            timed_out,
            left: left.map(str::to_owned),
            out: out.to_owned(),
            ..Ran::default()
        };
        let verdict = |tried: Ran| leftover_verdict(&tried, &tests, "unmutated", &targets);
        let what = "the unmutated run of bazhen-x tests::slow left sleep ×1 running".to_owned();
        let limit = r#"{"type":"test","event":"failed","name":"bazhen-x::bazhen_x$tests::slow","reason":"time limit exceeded"}"#;
        let passed = r#"{"type":"test","event":"ok","name":"bazhen-x::bazhen_x$tests::slow"}"#;
        assert_eq!(
            [
                verdict(ran(true, Some("sleep ×1"), "")),
                verdict(ran(false, Some("sleep ×1"), limit)),
                verdict(ran(false, Some("sleep ×1"), passed)),
                verdict(ran(true, None, limit)),
            ],
            [
                Some(Leftover::Excused(what.clone())),
                Some(Leftover::Excused(what.clone())),
                Some(Leftover::Leaked(what)),
                None,
            ]
        );
    }

    #[test]
    fn reads_how_long_cargo_says_the_build_took() {
        let report = "   Compiling bazhen-pid v0.1.0 (/w/crates/bazhen-pid)\n    Finished `test` \
                      profile [unoptimized + debuginfo] target(s) in 1m 05s\nNEXTEST ...\n";
        assert_eq!(
            (
                built_in(report).as_deref(),
                built_in("capped: stopped at the 5 min time cap"),
            ),
            (Some("1m 05s"), None)
        );
    }

    #[test]
    fn gives_a_mutants_run_half_again_the_unmutated_runs_time_from_once_to_three_times_the_least() {
        let secs = Duration::from_secs;
        assert_eq!(
            [
                mutant_run_ms(300_000, secs(100)),
                mutant_run_ms(300_000, secs(250)),
                mutant_run_ms(300_000, secs(400)),
                mutant_run_ms(300_000, secs(700)),
                mutant_run_ms(2000, Duration::from_millis(1999)),
            ],
            [300_000, 375_000, 600_000, 900_000, 2998]
        );
    }

    #[test]
    fn says_the_last_lines_of_output_printable_clipped_and_indented() {
        let many = (1..=25)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let long = "x".repeat(PRINTED_LINE_MAX + 1);
        assert_eq!(
            [
                indented_tail(&many),
                indented_tail("\u{1b}[31mred\u{1b}[39m\tand\r\n\n  \nplain  \n"),
                indented_tail(&long),
                indented_tail(&"x".repeat(PRINTED_LINE_MAX)),
                indented_tail(" \n\u{1b}[0m\n"),
            ],
            [
                (6..=25)
                    .map(|i| format!("  line {i}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
                "  red and\n  plain".to_owned(),
                format!("  {}…", "x".repeat(PRINTED_LINE_MAX - 1)),
                format!("  {}", "x".repeat(PRINTED_LINE_MAX)),
                "  (nothing)".to_owned(),
            ]
        );
    }

    #[test]
    fn ends_an_escape_nothing_terminates_rather_than_swallow_the_lines_after_it() {
        assert_eq!(
            indented_tail("A\u{1b}[\nnext\nB\u{1b}(x\nlast\u{1b}"),
            "  A [\n  next\n  B (x\n  last"
        );
    }

    #[test]
    fn leaves_out_of_capped_report_only_what_it_says_of_memory_used() {
        assert_eq!(
            without_capped_report(
                "capped: systemd-run is missing, so a watchdog checks memory instead\n\
                 ERR_PNPM_NO_OFFLINE_TARBALL\n\
                 capped: stopped at the 2m time cap\n\
                 capped: killed 1 process(es) at the 8.0 GiB memory cap\n\
                 capped: peak 0 MiB of 8.0 GiB\n\
                 capped: under the enclosing run's 8.0 GiB memory cap\n"
            ),
            "capped: systemd-run is missing, so a watchdog checks memory instead\n\
             ERR_PNPM_NO_OFFLINE_TARBALL\n\
             capped: stopped at the 2m time cap\n\
             capped: killed 1 process(es) at the 8.0 GiB memory cap"
        );
    }

    #[test]
    fn says_a_limit_in_seconds_as_falsify_does() {
        assert_eq!(
            [seconds(300_000), seconds(1500), seconds(1), seconds(2050)],
            ["300", "1.5", "0.001", "2.05"]
        );
    }

    #[test]
    fn says_a_span_in_minutes_when_it_is_whole_minutes() {
        assert_eq!(
            [
                span(Duration::from_mins(45)),
                span(Duration::from_secs(90)),
                span(Duration::ZERO),
                span(Duration::from_millis(1500))
            ],
            ["45 min", "90 s", "0 s", "1.5 s"]
        );
    }

    #[test]
    fn gives_a_test_four_times_its_unmutated_time_in_whole_seconds_from_10_s_to_120_s() {
        let limit = |ms: u64| test_limit(Some(Duration::from_millis(ms))).as_secs();
        assert_eq!(
            [
                test_limit(None).as_secs(),
                limit(20),
                limit(2500),
                limit(2600),
                limit(12_250),
                limit(30_000),
                limit(30_001),
                limit(600_000)
            ],
            [10, 10, 10, 11, 49, 120, 120, 120]
        );
    }

    fn test(path: &str) -> RustTest {
        RustTest {
            target: "bazhen-falsify::rail".to_owned(),
            path: path.to_owned(),
        }
    }

    #[test]
    fn ends_each_test_at_120_s_unmutated() {
        assert_eq!(
            Limits::unmutated(900_000),
            Limits {
                run_ms: 900_000,
                profile: "[profile.falsify]\nslow-timeout = { period = \"120s\", terminate-after = 1 }\nfail-fast = false\n".to_owned(),
            }
        );
    }

    #[test]
    fn ends_each_test_under_a_mutant_at_its_own_limit_naming_only_those_over_10_s() {
        let limits = Limits::under_mutants(
            300_000,
            &[
                (test("quick"), Some(Duration::from_millis(30))),
                (test("unknown"), None),
                (test("slow"), Some(Duration::from_millis(12_250))),
                (test("slower"), Some(Duration::from_mins(1))),
            ],
            false,
        );
        let ends =
            |s: u64| format!("slow-timeout = {{ period = \"{s}s\", terminate-after = 1 }}\n");
        let filter = |name: &str| test_filter(&test(name));
        assert_eq!(
            limits,
            Limits {
                run_ms: 300_000,
                profile: format!(
                    "[profile.falsify]\n{}fail-fast = false\n\
                     \n[[profile.falsify.overrides]]\nfilter = '{}'\n{}\
                     \n[[profile.falsify.overrides]]\nfilter = '{}'\n{}",
                    ends(10),
                    filter("slow"),
                    ends(49),
                    filter("slower"),
                    ends(120)
                ),
            }
        );
        let failing_fast = Limits::under_mutants(300_000, &[(test("quick"), None)], true);
        assert_eq!(
            failing_fast.profile,
            format!("[profile.falsify]\n{}fail-fast = true\n", ends(10))
        );
    }

    #[test]
    fn takes_the_run_limit_from_its_variable_or_refuses_one_it_cant_read() {
        let with = |value: &str| {
            run_timeout_ms(&Env::from([(TIMEOUT_VAR.into(), value.into())]))
                .map_err(|e| e.to_string())
        };
        assert_eq!(
            (
                run_timeout_ms(&Env::new()).ok(),
                with("").ok(),
                with("1500").ok(),
                with("0").is_err(),
                with("+5").is_err(),
                with("2147483648").is_err(),
            ),
            (Some(300_000), Some(300_000), Some(1500), true, true, true)
        );
    }
}
