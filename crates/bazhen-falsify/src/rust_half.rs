//! falsify's Rust half: it judges each Rust test a branch adds by the mutants of the code the
//! branch changed, in the run the vitest half starts. It runs only in a sandbox,
//! and every run of cargo it starts goes through `scripts/xtask.sh capped`, whose time cap is the
//! run's limit: it sends no signal itself. A SIGINT, SIGTERM or SIGHUP stops it once the command it
//! is running ends, and it removes its worktree; a SIGKILL leaves the worktree locked under its pid,
//! for the next run's sweep.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bazhen_rails::cargo_config::{self, Read};
use bazhen_rails::{Env, gate_env::gate_env};
use serde_json::{Value, json};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use crate::build_scope::{Scope, scope_of};
use crate::guards::breaks_of;
use crate::mutants::{Mutant, in_turn_by_file, mutant_listing, parse_mutants, unmutate};
use crate::nextest::{
    RustTest, TestEvent, added_rust_tests, filterable, libtest_targets, nextest_filter,
    packages_of, rust_test_ids, test_events, test_filter,
};
use crate::port::{
    added_fn_names, changed_files, is_product_rust, package_name, port_paths, port_refusal,
    test_binary_of, test_name,
};
use crate::test_code::{TestCode, failed_on_assertion};
use crate::worktrees::Worktree;

mod breaks;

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
const UNMUTATED_RUN_SCALE: u64 = 3;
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
const LIST_TIME: &str = "900s";
/// The memory cap on each run, inside the falsify task's own.
pub(crate) const RUN_MEMORY: &str = "8G";
/// nextest's libtest JSON is experimental; the version pins its shape.
const LIBTEST_JSON_VERSION: &str = "0.1";
/// The test gate's build options but its `--workspace`, so the tests falsify lists are the ones
/// the gate runs.
const TEST_BUILD: [&str; 8] = [
    "--all-features",
    "--locked",
    "--config",
    "build.rustc-wrapper=\"\"",
    "--config",
    "build.rustc-workspace-wrapper=\"\"",
    "--config",
    "build.rustc=\"rustc\"",
];
/// git's location variables, which would point git elsewhere.
const GIT_LOCATION_VARS: [&str; 6] = [
    "GIT_DIR",
    "GIT_INDEX_FILE",
    "GIT_WORK_TREE",
    "GIT_PREFIX",
    "GIT_OBJECT_DIRECTORY",
    "GIT_COMMON_DIR",
];
const KILLS_ENV: &str = "BZ_CAPPED_KILLS";
/// `pnpm install`'s arguments, then each mode it tries in turn, as the vitest half installs its
/// worktree's: a Rust test may run the tree's TypeScript.
pub(crate) const INSTALL_ARGS: [&str; 3] = ["install", "--frozen-lockfile", "--ignore-scripts"];
pub(crate) const INSTALL_MODES: [&str; 2] = ["--offline", "--prefer-offline"];
/// The limit on each pnpm command of the install.
pub(crate) const INSTALL_TIME: &str = "120s";
/// The most lines of a command's output falsify says.
const TAIL_LINES: usize = 20;
/// The most characters of a line falsify says.
const LINE_MAX: usize = 300;
const LEFT_RUNNING: &str = " process(es) its command left running";

/// What a test's judging came to: a mutant killed it, every break of its controls held, or
/// neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Killed,
    /// Added by a commit whose `Port:` trailers name the TypeScript test files it deletes, and
    /// passing unmutated.
    Ported,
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
}

/// The caller's environment less git's location variables.
pub(crate) fn isolated(env: &Env) -> Env {
    env.iter()
        .filter(|(name, _)| !GIT_LOCATION_VARS.iter().any(|v| name.as_os_str() == *v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

pub(crate) fn git(args: &[&str], dir: &Path, env: &Env) -> Result<String, Unjudged> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_clear()
        .envs(isolated(env))
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        return Err(Unjudged::Refused(format!(
            "falsify: git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The milliseconds `FALSIFY_RUST_TIMEOUT_MS` gives, from 1 to 2^31 - 1, or the default.
pub(crate) fn run_timeout_ms(env: &Env) -> Result<u64, Unjudged> {
    timeout_from(env, TIMEOUT_VAR, RUN_TIMEOUT_MS)
}

/// A run under a mutant's limit, build included: half again as long as the unmutated run took,
/// from `least_ms` to [`UNMUTATED_RUN_SCALE`] times it, so a branch whose tests take long
/// unmutated isn't cut short under every mutant.
fn mutant_run_ms(least_ms: u64, unmutated: Duration) -> u64 {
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

/// Says `line` on stderr, as falsify tells of its progress.
pub(crate) fn say(line: &str) {
    // Nothing is left to tell of a stderr that can't be written.
    let _ = writeln!(io::stderr(), "{line}");
}

/// `duration` in whole minutes, where it is some, else in seconds.
fn span(duration: Duration) -> String {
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

/// A run's output and what capped said of it.
#[derive(Debug, Default)]
struct Ran {
    out: String,
    /// How long cargo said the build took, as it says it: `5.41s`, `1m 05s`.
    built_in: Option<String>,
    timed_out: bool,
    memory_killed: bool,
    left: Option<String>,
}

/// The last lines of a command's output, printable, clipped and indented, or a note that it
/// printed nothing.
fn indented_tail(text: &str) -> String {
    let mut printable = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            // A terminal's control sequence: `ESC [`, its parameters, and a final letter.
            chars.next();
            while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
        } else if c == '\n' || !c.is_control() {
            printable.push(c);
        } else {
            printable.push(' ');
        }
    }
    let lines: Vec<&str> = printable
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return "  (nothing)".to_owned();
    }
    lines
        .iter()
        .skip(lines.len().saturating_sub(TAIL_LINES))
        .map(|line| {
            if line.chars().count() > LINE_MAX {
                let kept: String = line.chars().take(LINE_MAX - 1).collect();
                format!("  {kept}…")
            } else {
                format!("  {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A capped command's output less the lines of capped's report that say how much memory it used,
/// which crowd out what the command said. Any other line of capped's, such as one saying it
/// stopped or killed the command and why, stays.
fn without_capped_report(said: &str) -> String {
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
fn left_running(report: &str) -> Option<String> {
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
fn built_in(report: &str) -> Option<String> {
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
    profile: String,
}

impl Limits {
    /// The unmutated runs': every test has [`TEST_LIMIT_MOST`].
    pub(crate) fn unmutated(run_ms: u64) -> Self {
        Self {
            run_ms,
            profile: profile(TEST_LIMIT_MOST, &[]),
        }
    }

    /// A run under a mutant: each of `tests` has [`test_limit`] of how long it took unmutated.
    pub(crate) fn under_mutants(run_ms: u64, tests: &[(RustTest, Option<Duration>)]) -> Self {
        let longer: Vec<(String, Duration)> = tests
            .iter()
            .map(|(test, took)| (test_filter(test), test_limit(*took)))
            .filter(|(_, limit)| *limit > TEST_LIMIT_LEAST)
            .collect();
        Self {
            run_ms,
            profile: profile(TEST_LIMIT_LEAST, &longer),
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
/// by its filter, at its own. A test of a mutant that loops then ends, not the whole run.
fn profile(limit: Duration, longer: &[(String, Duration)]) -> String {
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
        "[profile.falsify]\n{}fail-fast = false\n{}",
        ends_at(&limit),
        overrides.concat()
    )
}

/// Runs the branch's tests and mutants in its worktree.
struct Runner<'a> {
    branch: &'a Branch,
    dir: PathBuf,
    timeout_ms: u64,
    /// Whether `FALSIFY_RUST_TIMEOUT_MS` set [`Runner::timeout_ms`], which then is each mutant's
    /// run's limit exactly.
    timeout_set: bool,
}

impl Runner<'_> {
    /// The gates' environment for cargo, building into falsify's own target folder.
    fn rust_env(&self) -> Env {
        cargo_env(&self.branch.top, &self.branch.env)
    }

    /// `capped`'s rail, from the tree falsify was built from.
    fn capped(&self) -> Command {
        let mut command = Command::new(self.branch.rail_root.join("scripts/xtask.sh"));
        command.arg("capped");
        command
    }

    /// Runs `command` in the worktree, its output to `file`, its stderr to `err_file` if given.
    fn capture(
        &self,
        mut command: Command,
        env: Env,
        file: &str,
        err_file: Option<&str>,
    ) -> Result<(bool, String, String), Unjudged> {
        let out_path = self.dir.join(file);
        command
            .current_dir(&self.dir)
            .env_clear()
            .envs(env)
            .stdin(Stdio::null())
            .stdout(fs::File::create(&out_path)?);
        if let Some(err) = err_file {
            command.stderr(fs::File::create(self.dir.join(err))?);
        }
        unless_stopped()?;
        let status = command.status()?;
        unless_stopped()?;
        let err = err_file.map_or(Ok(String::new()), |e| fs::read_to_string(self.dir.join(e)))?;
        Ok((status.success(), fs::read_to_string(out_path)?, err))
    }

    /// Runs `command` in the worktree, its stdout and stderr both to `log`: whether it succeeded,
    /// and what it said.
    fn logged(&self, mut command: Command, log: &str) -> Result<(bool, String), Unjudged> {
        let path = self.dir.join(log);
        let out = fs::File::create(&path)?;
        command
            .current_dir(&self.dir)
            .env_clear()
            .envs(isolated(&self.branch.env))
            .stdin(Stdio::null())
            .stderr(out.try_clone()?)
            .stdout(out);
        unless_stopped()?;
        let status = command.status()?;
        unless_stopped()?;
        Ok((status.success(), fs::read_to_string(path)?))
    }

    /// `pnpm <args>` in the worktree, under capped: the end of what it said if it failed.
    fn pnpm_failure(&self, args: &[&str], log: &str) -> Result<Option<String>, Unjudged> {
        let mut command = self.capped();
        command.args(["--memory", RUN_MEMORY, "--time", INSTALL_TIME, "--", "pnpm"]);
        command.args(args);
        let (ok, said) = self.logged(command, log)?;
        Ok((!ok).then(|| indented_tail(&without_capped_report(&said))))
    }

    /// Installs and builds the worktree's Node dependencies, as the vitest half does its own
    /// worktree's, when the tree has a pnpm lockfile.
    fn install_node(&self) -> Result<(), Unjudged> {
        if !self.dir.join("package.json").exists() || !self.dir.join("pnpm-lock.yaml").exists() {
            return Ok(());
        }
        let start = Instant::now();
        let mut said = Vec::new();
        for mode in INSTALL_MODES {
            let mut args = INSTALL_ARGS.to_vec();
            args.push(mode);
            let log = format!("falsify-install-{}.log", mode.trim_start_matches('-'));
            let Some(failed) = self.pnpm_failure(&args, &log)? else {
                if let Some(unbuilt) = self.pnpm_failure(&["rebuild"], "falsify-rebuild.log")? {
                    return Err(Unjudged::Refused(format!(
                        "falsify: `pnpm rebuild` couldn't run the dependencies' builds where the \
                         Rust tests run. A dependency with a build script has to be named in \
                         pnpm-workspace.yaml's allowBuilds, true to run it or false to leave it \
                         unbuilt.\n`pnpm rebuild` said:\n{unbuilt}"
                    )));
                }
                say(&format!(
                    "falsify: installed the Rust tests' Node dependencies in {} s",
                    start.elapsed().as_secs_f64().round()
                ));
                return Ok(());
            };
            said.push(format!("`pnpm install {mode}` said:\n{failed}"));
        }
        Err(Unjudged::Refused(format!(
            "falsify: couldn't install the Node dependencies where the Rust tests run; run `pnpm \
             install` and retry.\n{}",
            said.join("\n")
        )))
    }

    /// The nextest list report for the worktree as it stands, or `None` when it couldn't list
    /// the tests. A tree with no Cargo workspace has none.
    fn list_tests(&self) -> Result<Option<Value>, Unjudged> {
        if !self.dir.join("Cargo.toml").exists() {
            return Ok(Some(json!({ "rust-suites": {} })));
        }
        let mut command = self.capped();
        command.args(["--memory", RUN_MEMORY, "--time", LIST_TIME, "--"]);
        command.args(["cargo-nextest", "nextest", "list"]);
        command.args(Scope::Workspace.args());
        command.args(TEST_BUILD);
        command.args(["--message-format", "json"]);
        let (ok, out, _) = self.capture(command, self.rust_env(), "falsify-nextest.json", None)?;
        let report = serde_json::from_str::<Value>(&out).ok();
        Ok(report.filter(|r| ok && rust_test_ids(r).is_ok()))
    }

    /// The mutants cargo-mutants lists in the code the diff in `diff` touches, each file's in
    /// turn.
    fn list_mutants(&self, diff: &Path) -> Result<Vec<Mutant>, String> {
        let mut command = self.capped();
        command.args(["--memory", RUN_MEMORY, "--time", LIST_TIME, "--"]);
        command.args([
            "cargo-mutants",
            "mutants",
            "--list",
            "--json",
            "--no-config",
        ]);
        command.args(["--workspace", "--diff", "--in-diff"]);
        command.arg(diff);
        let (ok, out, _) = self
            .capture(command, self.rust_env(), "falsify-mutants.json", None)
            .map_err(|e| e.to_string())?;
        if !ok {
            return Err("cargo-mutants failed".to_owned());
        }
        let listing = mutant_listing(&out).map_err(|e| match std::error::Error::source(&e) {
            Some(cause) => format!("{e}: {cause}"),
            None => e.to_string(),
        })?;
        parse_mutants(&listing)
            .map(in_turn_by_file)
            .map_err(|e| e.to_string())
    }

    /// The crates a run of `tests` builds, from `report`, HEAD's list report, and cargo's
    /// metadata; or why it is the workspace.
    ///
    /// # Errors
    ///
    /// A stop that came while `cargo metadata` ran.
    fn scope(&self, report: &Value, tests: &[RustTest]) -> Result<Result<Scope, String>, Unjudged> {
        let owners = match packages_of(report, tests) {
            Ok(owners) => owners,
            Err(e) => return Ok(Err(e.to_string())),
        };
        Ok(self
            .metadata()?
            .and_then(|metadata| scope_of(&metadata, &owners).map_err(|e| e.to_string())))
    }

    /// Runs `tests` once, within `limits`, in a capped scope of their own, and returns nextest's
    /// libtest-json-plus output, however it exited, and what capped said of it.
    fn run_tests(
        &self,
        scope: &Scope,
        tests: &[RustTest],
        limits: &Limits,
    ) -> Result<Ran, Unjudged> {
        let profile_file = self.dir.join("falsify-nextest.toml");
        fs::write(&profile_file, &limits.profile)?;
        let kills = self.dir.join("falsify-memory-kills");
        if kills.exists() {
            fs::remove_file(&kills)?;
        }
        let mut env = self.rust_env();
        env.insert("NEXTEST_EXPERIMENTAL_LIBTEST_JSON".into(), "1".into());
        env.insert(KILLS_ENV.into(), kills.clone().into_os_string());
        // A backtrace names product code, which would read as a crash rather than an assertion.
        env.remove(&OsString::from("RUST_BACKTRACE"));
        env.remove(&OsString::from("RUST_LIB_BACKTRACE"));
        let time = format!("{}s", limits.run_ms.div_ceil(1000));
        let mut command = self.capped();
        command.args(["--own-scope", "--memory", RUN_MEMORY, "--time", &time, "--"]);
        command.args(["cargo-nextest", "nextest", "run"]);
        command.args(scope.args());
        command.args(TEST_BUILD);
        command.arg("--tool-config-file");
        let mut profile = OsString::from("falsify:");
        profile.push(profile_file);
        command.arg(profile);
        command.args([
            "--profile",
            "falsify",
            "--message-format",
            "libtest-json-plus",
        ]);
        command.args(["--message-format-version", LIBTEST_JSON_VERSION]);
        // Only a sandbox runs this half, so a test ignored as signalling processes is judged too.
        command.args(["--run-ignored", "all", "-E", &nextest_filter(tests)]);
        let (_, out, err) = self.capture(
            command,
            env,
            "falsify-results.json",
            Some("falsify-capped.log"),
        )?;
        Ok(Ran {
            out,
            built_in: built_in(&err),
            timed_out: err
                .lines()
                .any(|l| l.starts_with("capped: stopped at the ") && l.ends_with(" time cap")),
            memory_killed: kills.exists(),
            left: left_running(&err),
        })
    }

    /// Applies `mutant` and, only if its file really changed, runs `body`; then undoes it,
    /// whatever happened. False when the patch left the file as it was, so nothing ran.
    fn with_mutant(
        &self,
        mutant: &Mutant,
        body: impl FnOnce() -> Result<(), Unjudged>,
    ) -> Result<bool, Unjudged> {
        let path = self.dir.join(&mutant.file);
        if !path.exists() {
            return Ok(false);
        }
        let original = fs::read(&path)?;
        let patch_file = self.dir.join("falsify-mutant.patch");
        fs::write(&patch_file, &mutant.patch)?;
        let env = &self.branch.env;
        // Not applied, the file is unchanged, which is what decides.
        let _ = git(&["apply", &patch_file.to_string_lossy()], &self.dir, env);
        let applied = fs::read(&path)? != original;
        let ran = if applied { body() } else { Ok(()) };
        let undone = git(&["checkout", "--quiet", "--", &mutant.file], &self.dir, env);
        ran?;
        undone?;
        if fs::read(&path)? != original {
            return Err(Unjudged::Refused(format!(
                "falsify: couldn't undo the mutant {}",
                mutant.name
            )));
        }
        Ok(applied)
    }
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
fn ported(runner: &Runner<'_>, added: &[RustTest]) -> Result<BTreeMap<String, String>, Unjudged> {
    let branch = runner.branch;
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
        branch,
        dir: worktree.dir.clone(),
        timeout_ms,
        timeout_set: branch
            .env
            .get(&OsString::from(TIMEOUT_VAR))
            .is_some_and(|value| !value.is_empty()),
    };
    let before = runner.list_tests()?;
    git(
        &["checkout", "--quiet", "--detach", &branch.head],
        &dir,
        &branch.env,
    )?;
    let after = runner.list_tests()?;
    let base_short: String = branch.base.chars().take(12).collect();
    let Some(after) = after else {
        return Err(Unjudged::Refused(format!(
            "falsify: `cargo-nextest nextest list` failed at HEAD, so the Rust tests the branch \
             adds are unknown. Run `make test-rust` there to see why; if cargo-nextest is \
             missing, install it: {}",
            install_command(&branch.rail_root, "cargo-nextest")
        )));
    };
    let Some(before) = before else {
        return Err(Unjudged::Refused(format!(
            "falsify: `cargo-nextest nextest list` failed at the base, {base_short}, so the tests \
             the branch adds can't be told from those it keeps. Run `make test-rust` there to see \
             why"
        )));
    };
    let at_base = rust_test_ids(&before).map_err(|e| Unjudged::Refused(e.to_string()))?;
    let at_head = rust_test_ids(&after).map_err(|e| Unjudged::Refused(e.to_string()))?;
    let added = added_rust_tests(&at_base, &at_head);
    if added.is_empty() {
        return Ok(Judgement::default());
    }
    let log = git(
        &[
            "log",
            "--format=%H%x00%B%x00",
            &format!("{}..{}", branch.base, branch.head),
        ],
        &branch.top,
        &branch.env,
    )?;
    let breaks = breaks::rust_breaks(&breaks_of(&log), &added);
    if let Some(refused) = breaks::too_many(&breaks) {
        return Err(Unjudged::Refused(refused));
    }
    let judged = mutate(
        &runner,
        &after,
        (&added, &breaks),
        &at_base.into_iter().collect(),
        (max_mutants, deadline, elapsed),
    );
    drop(worktree);
    judged
}

/// Judges each new test in the worktree at HEAD. One a Rust control names is judged by its
/// breaks (`breaks`): CONTROLLED when every one held, else INVALID. Every other test is judged by
/// the mutants of the code the branch changed: KILLED by the first mutant it fails on with a panic
/// of its own, else INVALID. Each mutant is applied, proved to have changed its file, run against
/// the tests not yet killed, and undone, and the run starts no more once every test is killed,
/// `max_mutants` have run, or `elapsed` reaches `deadline`, which the breaks, run first, count
/// against too.
fn mutate(
    runner: &Runner<'_>,
    report: &Value,
    (added, breaks): (&[RustTest], &[breaks::RustBreak]),
    at_base: &BTreeSet<String>,
    (max_mutants, deadline, elapsed): (usize, Duration, &dyn Fn() -> Duration),
) -> Result<Judgement, Unjudged> {
    let branch = runner.branch;
    let dir = &runner.dir;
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
    // The tests a control names, which its breaks judge rather than the mutants.
    let by_controls: BTreeSet<String> = breaks
        .iter()
        .flat_map(|b| &b.tests)
        .map(RustTest::key)
        .filter(|k| runnable_keys.contains(k))
        .collect();
    let range = [branch.base.as_str(), branch.head.as_str()];
    let diff = git(
        &["diff", "-M", range[0], range[1], "--", "*.rs"],
        dir,
        &branch.env,
    )?;
    if diff.is_empty() && by_controls.is_empty() {
        return Ok(Judgement {
            verdicts: added
                .iter()
                .map(|t| match unrunnable(t, at_base, &shared) {
                    Some(why) => to_rename(t, why),
                    None => invalid(t, "no Rust source changed"),
                })
                .collect(),
            ..Judgement::default()
        });
    }
    let mutants = if diff.is_empty() {
        Vec::new()
    } else {
        let diff_file = dir.join("falsify-rust.diff");
        fs::write(&diff_file, &diff)?;
        runner.list_mutants(&diff_file).map_err(|why| {
            Unjudged::Refused(format!(
                "falsify: `cargo-mutants mutants --list` failed ({why}), so the new Rust tests \
                 can't be judged. Run it in the repository to see why; if cargo-mutants is \
                 missing, install it: {}",
                install_command(&branch.rail_root, "cargo-mutants")
            ))
        })?
    };
    let targets = libtest_targets(report).map_err(|e| Unjudged::Refused(e.to_string()))?;
    // Read before any break or mutant is applied: where a failure points is judged against the
    // source as the branch has it.
    let mut sources = BTreeMap::new();
    for file in git(&["ls-files", "--", "crates/*.rs"], dir, &branch.env)?.lines() {
        if !file.is_empty() {
            sources.insert(file.to_owned(), fs::read_to_string(dir.join(file))?);
        }
    }
    let test_code = TestCode::new(&sources);
    // Before any test runs, so a break falsify refuses costs no run.
    let checked = if by_controls.is_empty() {
        Vec::new()
    } else {
        breaks::check(runner, report, &sources, breaks, &runnable_keys)?
    };
    let mut held = breaks::Held::of(&checked);
    let breaks_run = by_controls.iter().any(|k| !held.unheld.contains_key(k));
    let port = ported(runner, added)?;
    let is_ported = |t: &RustTest| port.contains_key(&t.key());
    // A ported test is judged by its unmutated run alone, so a branch that only ports runs it too.
    let judging = !runnable.is_empty()
        && (!mutants.is_empty() || breaks_run || runnable.iter().any(is_ported));
    // At HEAD and before any break or mutant, which change only Rust, so every run sees the same
    // install.
    if judging {
        runner.install_node()?;
    }
    let mut scope = Scope::Workspace;
    if judging {
        match runner.scope(report, &runnable)? {
            Ok(Scope::Packages(names)) => {
                say(&format!(
                    "falsify: the Rust runs build only the crates the new tests' crates need: {}",
                    names.join(", ")
                ));
                scope = Scope::Packages(names);
            }
            Ok(Scope::Workspace) => say(
                "falsify: the Rust runs build the whole workspace, every crate of which the new \
                 tests' crates need",
            ),
            Err(why) => say(&format!(
                "falsify: the Rust runs build the whole workspace, as the crates the new tests \
                 need can't be told: {why}"
            )),
        }
    }
    let unmutated_limits = Limits::unmutated(runner.timeout_ms.saturating_mul(UNMUTATED_RUN_SCALE));
    let unmutated_start = Instant::now();
    let mut unmutated = if judging {
        runner.run_tests(&scope, &runnable, &unmutated_limits)?
    } else {
        Ran::default()
    };
    // How long the run the verdicts compare against took, build included.
    let mut unmutated_took = unmutated_start.elapsed();
    let mut leaked = Vec::new();
    // A run without a mutant that leaves processes running shows a test's own leak, which fails
    // falsify, as it would any run around it; unless a test of it was ended at a time limit, since
    // that test died before it could stop what it started, and it is judged invalid already.
    let mut judge_leftovers = |tried: &Ran, tests: &[RustTest], which: &str| {
        let Some(left) = &tried.left else { return };
        let ended = tried.timed_out
            || test_events(&tried.out, &targets)
                .iter()
                .any(TestEvent::timed_out);
        let names: Vec<String> = tests.iter().map(RustTest::key).collect();
        let what = format!(
            "the {which} run of {} left {left} running",
            names.join(", ")
        );
        if ended {
            say(&format!(
                "falsify: {what}, stopped with it, after a test was ended at its time limit"
            ));
        } else {
            leaked.push(what);
        }
    };
    judge_leftovers(&unmutated, &runnable, "unmutated");
    // Every verdict compares two builds of one scope, and a test the narrower build fails isn't
    // judged by it: a crate unified with fewer features there than in the gate's build. A test
    // that doesn't pass in the workspace's build either, such as one ignored outside a sandbox,
    // keeps the narrower build, and then a test is judged only if it passed in both builds.
    let mut passed_wide: Option<BTreeSet<String>> = None;
    if matches!(scope, Scope::Packages(_)) {
        let narrow = passing(&test_events(&unmutated.out, &targets));
        if !runnable.iter().all(&narrow) {
            let whole_start = Instant::now();
            let whole = runner.run_tests(&Scope::Workspace, &runnable, &unmutated_limits)?;
            let whole_took = whole_start.elapsed();
            judge_leftovers(&whole, &runnable, "unmutated");
            let wide = passing(&test_events(&whole.out, &targets));
            if runnable.iter().any(|t| wide(t) && !narrow(t)) {
                say(
                    "falsify: a new Rust test passed unmutated only built with the whole \
                     workspace, so the Rust runs build the whole workspace",
                );
                scope = Scope::Workspace;
                unmutated = whole;
                unmutated_took = whole_took;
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
    let unmutated_events = test_events(&unmutated.out, &targets);
    let passed_unmutated = passing(&unmutated_events);
    let ran_out_unmutated: BTreeSet<&str> = unmutated_events
        .iter()
        .filter(|e| e.timed_out())
        .map(|e| e.test.as_str())
        .collect();
    let passed = |t: &RustTest| {
        passed_unmutated(t)
            && passed_wide
                .as_ref()
                .is_none_or(|wide| wide.contains(&t.key()))
    };
    let passing_tests: Vec<RustTest> = runnable.iter().filter(|t| passed(t)).cloned().collect();
    let passed_ported: BTreeSet<String> = passing_tests
        .iter()
        .filter(|t| is_ported(t))
        .map(RustTest::key)
        .collect();
    if judging {
        say(&format!(
            "falsify: {} run unmutated in {} s, {} passing",
            counted(runnable.len(), "new Rust test"),
            unmutated_start.elapsed().as_secs_f64().round(),
            passing_tests.len()
        ));
    }
    // Nothing else keeps a run's output, so a test that fails without a mutant says why here.
    for t in runnable.iter().filter(|t| !passed_unmutated(t)) {
        let printed = unmutated_events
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
    let took: BTreeMap<&str, Duration> = unmutated_events
        .iter()
        .filter(|e| e.event == "ok")
        .filter_map(|e| Some((e.test.as_str(), e.exec_time?)))
        .collect();
    let run_ms = if runner.timeout_set {
        runner.timeout_ms
    } else {
        mutant_run_ms(runner.timeout_ms, unmutated_took)
    };
    let limits = Limits::under_mutants(
        run_ms,
        &passing_tests
            .iter()
            .map(|t| (t.clone(), took.get(t.key().as_str()).copied()))
            .collect::<Vec<_>>(),
    );
    if judging {
        breaks::run_breaks(
            &breaks::BreakRuns {
                runner,
                scope: &scope,
                limits: &limits,
                targets: &targets,
                test_code: &test_code,
            },
            &checked,
            &passed,
            (deadline, elapsed),
            &mut judge_leftovers,
            &mut held,
        )?;
    }
    let mut pending: Vec<RustTest> = passing_tests
        .iter()
        .filter(|t| !by_controls.contains(&t.key()) && !is_ported(t))
        .cloned()
        .collect();
    let mut killed_by: BTreeMap<String, String> = BTreeMap::new();
    let mut judgement = Judgement {
        total: mutants.len(),
        mutant_run_ms: run_ms,
        ..Judgement::default()
    };
    let mut past_deadline = false;
    for mutant in &mutants {
        if pending.is_empty() || judgement.ran == max_mutants {
            break;
        }
        if elapsed() >= deadline {
            past_deadline = true;
            say(&format!(
                "falsify: the Rust half's {} deadline passed after {} of {}, with {} unkilled",
                span(deadline),
                judgement.ran + judgement.unapplied.len(),
                counted(mutants.len(), "mutant"),
                counted(pending.len(), "new Rust test")
            ));
            break;
        }
        let original = unmutate(&mutant.patch, &mutant.file);
        let mut out_of_time = false;
        let mut out_of_memory = false;
        let mut built = None;
        let mut failed_under = |tests: &[RustTest]| -> Result<Vec<RustTest>, Unjudged> {
            let tried = runner.run_tests(&scope, tests, &limits)?;
            built = built.take().or(tried.built_in);
            out_of_time |= tried.timed_out;
            out_of_memory |= tried.memory_killed;
            let failed: BTreeSet<String> = test_events(&tried.out, &targets)
                .iter()
                .filter(|r| failed_on_assertion(r, |f, l| test_code.holds(&original, f, l)))
                .map(|r| r.test.clone())
                .collect();
            Ok(tests
                .iter()
                .filter(|t| failed.contains(&t.key()))
                .cloned()
                .collect())
        };
        let mut confirmed = Vec::new();
        let against = pending.len();
        let start = Instant::now();
        let applied = runner.with_mutant(mutant, || {
            judgement.ran += 1;
            let candidates = failed_under(&pending)?;
            // Run once more, so a test that fails now and then isn't credited to whichever mutant
            // it happened to fail under.
            if !candidates.is_empty() {
                confirmed = failed_under(&candidates)?;
            }
            Ok(())
        })?;
        if !applied {
            judgement.unapplied.push(mutant.name.clone());
        }
        if out_of_time {
            judgement.timed_out.push(mutant.name.clone());
        }
        if out_of_memory {
            judgement.memory_killed.push(mutant.name.clone());
        }
        if !confirmed.is_empty() {
            // And once with the mutant undone: a test that fails without it too, from state an
            // earlier run left behind, failed for some other reason than the mutant.
            let recheck = runner.run_tests(&scope, &confirmed, &limits)?;
            judge_leftovers(&recheck, &confirmed, "recheck");
            let passes_again = passing(&test_events(&recheck.out, &targets));
            for t in confirmed.iter().filter(|t| passes_again(t)) {
                killed_by.insert(t.key(), mutant.name.clone());
            }
            pending.retain(|t| !killed_by.contains_key(&t.key()));
        }
        if applied {
            let stopped = [
                (out_of_time, " (timed out)"),
                (out_of_memory, " (memory-killed)"),
            ]
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, what)| *what)
            .collect::<String>();
            let built = built.map_or_else(String::new, |took| format!(", built in {took}"));
            say(&format!(
                "falsify: mutant {} of at most {max_mutants} ({} listed), against {}, killed {} \
                 in {} s{built}{stopped}: {}",
                judgement.ran,
                mutants.len(),
                counted(against, "test"),
                against - pending.len(),
                start.elapsed().as_secs_f64().round(),
                mutant.name
            ));
        }
    }
    let capped = !pending.is_empty()
        && judgement.ran == max_mutants
        && judgement.ran + judgement.unapplied.len() < mutants.len();
    let timeout = seconds(unmutated_limits.run_ms);
    // A test no mutant killed while some mutants' runs were ended at their limit may have been
    // ended with them, before it could fail.
    let hit_cap = match judgement.timed_out.len() {
        0 => String::new(),
        n => format!(
            ", and the runs of {} hit their {} s limit",
            counted(n, "mutant"),
            seconds(run_ms)
        ),
    };
    let tried = judgement.ran + judgement.unapplied.len();
    judgement.verdicts = added
        .iter()
        .map(|t| {
            if let Some(why) = unrunnable(t, at_base, &shared) {
                return to_rename(t, why);
            }
            if let Some(by) = killed_by.get(&t.key()) {
                return Verdict {
                    test: t.clone(),
                    outcome: Outcome::Killed,
                    note: format!(" (by {by})"),
                    rename: false,
                };
            }
            let key = t.key();
            if let (true, Some(note)) = (passed_ported.contains(&key), port.get(&key)) {
                return Verdict {
                    test: t.clone(),
                    outcome: Outcome::Ported,
                    note: note.clone(),
                    rename: false,
                };
            }
            if let Some(why) = held.unheld.get(&key) {
                return unheld(t, why);
            }
            let why = if unmutated.timed_out && !passed_unmutated(t) {
                format!("the unmutated run timed out after {timeout} s")
            } else if unmutated.memory_killed && !passed_unmutated(t) {
                "a test process was killed at the memory cap unmutated".to_owned()
            } else if ran_out_unmutated.contains(key.as_str()) {
                format!("ran past its {} limit unmutated", span(TEST_LIMIT_MOST))
            } else if !passed_unmutated(t) {
                "fails or doesn't run unmutated".to_owned()
            } else if passed_wide
                .as_ref()
                .is_some_and(|wide| !wide.contains(&key))
            {
                "passed unmutated built with only the crates it needs, but not built with the \
                 whole workspace"
                    .to_owned()
            } else if by_controls.contains(&key) {
                return match held.held.get(&key) {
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
            } else if diff.is_empty() {
                "no Rust source changed".to_owned()
            } else if mutants.is_empty() && !is_ported(t) {
                "the change has no code to mutate".to_owned()
            } else if past_deadline {
                format!(
                    "no mutant failed it on an assertion before the Rust half's {} deadline, \
                     after {} of the change's {}{hit_cap}",
                    span(deadline),
                    tried,
                    counted(mutants.len(), "mutant")
                )
            } else if capped {
                format!(
                    "no mutant failed it on an assertion within the first {max_mutants}{hit_cap}"
                )
            } else {
                format!("no mutant of the change failed it on an assertion{hit_cap}")
            };
            if by_controls.contains(&key) {
                return unheld(t, &why);
            }
            invalid(t, &why)
        })
        .collect();
    judgement.leaked = leaked;
    Ok(judgement)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let long = "x".repeat(LINE_MAX + 1);
        assert_eq!(
            [
                indented_tail(&many),
                indented_tail("\u{1b}[31mred\u{1b}[39m\tand\r\n\n  \nplain  \n"),
                indented_tail(&long),
                indented_tail(&"x".repeat(LINE_MAX)),
                indented_tail(" \n\u{1b}[0m\n"),
            ],
            [
                (6..=25)
                    .map(|i| format!("  line {i}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
                "  red and\n  plain".to_owned(),
                format!("  {}…", "x".repeat(LINE_MAX - 1)),
                format!("  {}", "x".repeat(LINE_MAX)),
                "  (nothing)".to_owned(),
            ]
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
