//! Port-cover, `scripts/xtask.sh falsify --port-cover [--base <ref>]`: checks each `Ported:` pair
//! falsify leaves to it (docs/standards/testing.md). The Rust test must fail under every mutant
//! the TypeScript test it replaces failed under, of mutants sampled on the lines that test ran.
//!
//! The TypeScript test runs at the base, the only commit that has it, first alone against a build
//! for coverage, to find the lines it runs, then whole-file once per mutant; the Rust test runs at
//! HEAD once per mutant. One mutant means the same code at both only when the branch changed no
//! source the binary is built from, so a branch that did is refused: a port is test-only.
//!
//! The holder and CLI suites start their binary with an environment of their own, so the profile
//! path reaches it through a script at the path they run, which sets it and execs the coverage
//! build. Its profile is continuous, so a process the test ends with a `SIGKILL` keeps its lines.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use bazhen_rails::Env;
use serde_json::Value;

use crate::build_scope::Scope;
use crate::controls::uncontrolled_rust_tests;
use crate::mutants::{Mutant, mutant_listing, parse_mutants, unmutate};
use crate::nextest::{RustTest, libtest_targets, rust_test_ids, test_events};
use crate::ported::{Port, ported_trailers};
use crate::rust_half::{
    Branch, LIST_TIME, Limits, RUN_MEMORY, Runner, TIMEOUT_VAR, UNMUTATED_RUN_SCALE, Unjudged,
    cargo_config_refused, git, install_command, mutant_run_ms, passing, run_timeout_ms,
    stop_on_signals, timeout_from,
};
use crate::test_code::{TestCode, failed_on_assertion};
use crate::vitest_half::{
    Repo, VITEST_TIMEOUT_MS, VITEST_TIMEOUT_VAR, branch_messages, branch_ports, fresh_dir,
    from_root, install, merge_base, serve_reader, step_env, tell,
};
use crate::worktrees::{Worktree, sweep_stale};

/// Each test's status in a vitest report, by its file and title.
type Statuses = BTreeMap<(String, String), String>;

/// The statuses vitest's JSON report gives a test it didn't run.
const SKIPPED: [&str; 3] = ["skipped", "pending", "todo"];
/// The lines run in each file, by its path in the worktree.
type Lines = BTreeMap<String, BTreeSet<u32>>;

/// What a pair's mutants came to: those each side failed under, and how many were on its lines.
#[derive(Debug, Clone, Default)]
struct Tally {
    ts: BTreeSet<String>,
    rust: BTreeSet<String>,
    on: usize,
}

/// The mutants each pair is given on lines its TypeScript test ran, where it has that many.
pub const MUTANTS_PER_PAIR: usize = 3;
/// The most mutants one run tries: each costs a build at the base and runs of both files.
pub const MAX_MUTANTS: usize = 30;
/// The seed mutants are sampled with, so a branch is always given the same ones.
const SEED: u64 = 0x0484_c0de;
/// Where the coverage build goes, inside the base worktree's target folder.
const COVER_TARGET: &str = "target/port-cover";
/// Each build's limit.
const BUILD_TIMEOUT_MS: u64 = 900_000;
/// Builds the profile from the counters as the program runs, so a killed process keeps them.
const COVER_FLAGS: &str = "-C instrument-coverage -C llvm-args=-runtime-counter-relocation";

/// A TypeScript suite whose tests port-cover checks ports of, by the binary it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shape {
    /// tests/holder, which runs `target/debug/bazhen-holder`.
    Holder,
    /// tests/cli, which runs the CLI `BAZHEN_CLI` names.
    Cli,
}

impl Shape {
    /// The package whose binary the suite runs, and so whose crate the Rust test is in.
    #[must_use]
    pub fn package(self) -> &'static str {
        match self {
            Self::Holder => "bazhen-holder",
            Self::Cli => "bazhen",
        }
    }

    fn project(self) -> &'static str {
        match self {
            Self::Holder => "holder",
            Self::Cli => "cli",
        }
    }

    /// The packages the suite's runs need built: the binary and those it starts.
    fn built(self) -> &'static [&'static str] {
        match self {
            Self::Holder => &[
                "bazhen-holder",
                "bazhen-holder-engine",
                "bazhen-stand-in-daemon",
            ],
            Self::Cli => &["bazhen", "bazhen-hook", "bazhen-holder-engine"],
        }
    }
}

/// The suite a TypeScript test is in, or why port-cover doesn't check a port of it.
///
/// # Errors
///
/// A test of tests/api, which waits for R10, or of any other suite.
pub fn shape_of(file: &str) -> Result<Shape, String> {
    if file.starts_with("tests/holder/") {
        Ok(Shape::Holder)
    } else if file.starts_with("tests/cli/") {
        Ok(Shape::Cli)
    } else if file.starts_with("tests/api/") {
        Err(format!(
            "{file} is an api test, and port-cover doesn't check api ports yet: they run the \
             real agents, which its budget can't fit until the api suite's own port (R10)"
        ))
    } else {
        Err(format!(
            "{file} isn't a tests/holder or tests/cli test, the suites port-cover checks ports of"
        ))
    }
}

/// The package a Rust test's target is in: `bazhen-holder::holder` is in `bazhen-holder`.
#[must_use]
pub fn crate_of(target: &str) -> &str {
    target.split("::").next().unwrap_or(target)
}

/// Why port-cover won't check `port`, if it won't.
#[must_use]
pub fn pair_refusal(port: &Port) -> Option<String> {
    let shape = match shape_of(&port.from.file) {
        Ok(shape) => shape,
        Err(why) => return Some(why),
    };
    let package = crate_of(&port.to.target);
    (package != shape.package()).then(|| {
        format!(
            "{} › {} is in {package}, and a port of a {} test goes to {}, the crate whose binary \
             it ran",
            port.to.target,
            port.to.path,
            shape.project(),
            shape.package()
        )
    })
}

/// The folders, relative to `root`, of `package` and each workspace member it is built from, by
/// its normal and build dependencies, from `cargo metadata --no-deps`.
#[must_use]
pub fn built_from(metadata: &Value, package: &str, root: &str) -> BTreeSet<String> {
    let packages: BTreeMap<&str, &Value> = metadata
        .get("packages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p.get("name")?.as_str()?, p)))
        .collect();
    let mut seen = BTreeSet::new();
    let mut folders = BTreeSet::new();
    let mut left = vec![package];
    while let Some(name) = left.pop() {
        let Some(p) = packages.get(name).filter(|_| seen.insert(name)) else {
            continue;
        };
        if let Some(folder) = p
            .get("manifest_path")
            .and_then(Value::as_str)
            .and_then(|m| m.strip_suffix("/Cargo.toml"))
            .and_then(|m| m.strip_prefix(root))
        {
            folders.insert(folder.trim_start_matches('/').to_owned());
        }
        for dep in p
            .get("dependencies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let kind = dep.get("kind").and_then(Value::as_str);
            if dep.get("path").is_some()
                && kind != Some("dev")
                && let Some(name) = dep.get("name").and_then(Value::as_str)
            {
                left.push(name);
            }
        }
    }
    folders
}

/// The files of `changed` that make a branch more than a port: any in a crate folder of
/// `crates` but in its tests/ folder, and the workspace's own build inputs.
#[must_use]
pub fn not_test_only(changed: &[&str], crates: &BTreeSet<String>) -> Vec<String> {
    const BUILD_INPUTS: [&str; 3] = ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"];
    changed
        .iter()
        .filter(|path| {
            BUILD_INPUTS.contains(path)
                || path.starts_with(".cargo/")
                || crates.iter().any(|c| {
                    path.strip_prefix(c.as_str())
                        .and_then(|rest| rest.strip_prefix('/'))
                        .is_some_and(|rest| !rest.starts_with("tests/"))
                })
        })
        .map(|p| (*p).to_owned())
        .collect()
}

/// The lines an lcov export counts as run, by file relative to `root`; files outside it skipped.
#[must_use]
pub fn covered_lines(lcov: &str, root: &str) -> BTreeMap<String, BTreeSet<u32>> {
    let mut covered: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
    let mut file: Option<String> = None;
    for line in lcov.lines() {
        if let Some(path) = line.strip_prefix("SF:") {
            file = path
                .strip_prefix(root)
                .map(|p| p.trim_start_matches('/').to_owned());
        } else if let (Some(f), Some(da)) = (&file, line.strip_prefix("DA:")) {
            let mut parts = da.split(',');
            if let (Some(Ok(n)), Some(Ok(count))) = (
                parts.next().map(str::parse::<u32>),
                parts.next().map(str::parse::<u64>),
            ) && count > 0
            {
                covered.entry(f.clone()).or_default().insert(n);
            }
        }
    }
    covered
}

/// Each mutant's file and the lines it spans, by name, from a `cargo mutants --list --json`.
#[must_use]
pub fn mutant_spans(listing: &Value) -> BTreeMap<String, (String, u32, u32)> {
    let line = |m: &Value, end: &str| {
        m.pointer(&format!("/span/{end}/line"))
            .and_then(Value::as_u64)
            .and_then(|l| u32::try_from(l).ok())
    };
    listing
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let name = m.get("name")?.as_str()?.to_owned();
            let file = m.get("file")?.as_str()?.to_owned();
            Some((name, (file, line(m, "start")?, line(m, "end")?)))
        })
        .collect()
}

/// A number that orders `name` the same way on every run, for `seed`: FNV-1a.
fn shuffled_key(seed: u64, name: &str) -> u64 {
    seed.to_le_bytes()
        .iter()
        .chain(name.as_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// The mutants to run, by name: in an order fixed by the seed, each taken while some pair whose
/// lines it is on has fewer than `per_pair`, until every pair has them or `max` are taken.
/// `on_lines` gives each mutant the pairs, by index, whose lines it is on.
#[must_use]
pub fn sampled(
    on_lines: &BTreeMap<String, BTreeSet<usize>>,
    pairs: usize,
    per_pair: usize,
    max: usize,
) -> Vec<String> {
    let mut order: Vec<&String> = on_lines.keys().collect();
    order.sort_by_key(|name| (shuffled_key(SEED, name), (*name).clone()));
    let mut given = vec![0_usize; pairs];
    let mut taken = Vec::new();
    for name in order {
        if taken.len() >= max || given.iter().all(|g| *g >= per_pair) {
            break;
        }
        let on = &on_lines[name];
        if on
            .iter()
            .any(|&p| given.get(p).is_some_and(|g| *g < per_pair))
        {
            for &p in on {
                if let Some(g) = given.get_mut(p) {
                    *g += 1;
                }
            }
            taken.push(name.clone());
        }
    }
    taken
}

/// What a pair's runs came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cover {
    /// The Rust test failed under each mutant the TypeScript test failed under: these.
    Covered(BTreeSet<String>),
    /// The TypeScript test failed under these, and the Rust test didn't.
    Missed(BTreeSet<String>),
    /// The TypeScript test failed under none, so the pair holds only with a `Control:` showing
    /// the Rust test can fail; whether the branch has one.
    KillsNone { controlled: bool },
    /// No viable mutant was on the TypeScript test's lines, so nothing checked the pair.
    NoMutants,
}

impl Cover {
    #[must_use]
    pub fn holds(&self) -> bool {
        matches!(
            self,
            Self::Covered(_) | Self::KillsNone { controlled: true }
        )
    }
}

/// The verdict on a pair from the mutants each side failed under.
#[must_use]
pub fn cover(
    ts_kills: &BTreeSet<String>,
    rust_kills: &BTreeSet<String>,
    controlled: bool,
    on_lines: usize,
) -> Cover {
    if on_lines == 0 {
        return Cover::NoMutants;
    }
    if ts_kills.is_empty() {
        return Cover::KillsNone { controlled };
    }
    let missed: BTreeSet<String> = ts_kills.difference(rust_kills).cloned().collect();
    if missed.is_empty() {
        Cover::Covered(ts_kills.clone())
    } else {
        Cover::Missed(missed)
    }
}

/// The line port-cover says of a pair: its verdict, and of `on_lines` mutants on its lines.
#[must_use]
pub fn cover_line(port: &Port, verdict: &Cover, on_lines: usize) -> String {
    let rust = format!("{} › {}", port.to.target, port.to.path);
    let ts = format!("{} › {}", port.from.file, port.from.title);
    let list = |names: &BTreeSet<String>| names.iter().cloned().collect::<Vec<_>>().join("; ");
    match verdict {
        Cover::Covered(kills) => format!(
            "port-cover: COVERED {rust} (from {ts}): it fails under each of the {} mutant(s) the \
             TypeScript test failed under, of {on_lines} on that test's lines",
            kills.len()
        ),
        Cover::Missed(missed) => format!(
            "port-cover: MISSED {rust} (from {ts}): the TypeScript test failed under {}, and the \
             Rust test passed",
            list(missed)
        ),
        Cover::KillsNone { controlled: true } => format!(
            "port-cover: COVERED {rust} (from {ts}): the TypeScript test failed under none of the \
             {on_lines} mutant(s) on its lines, and a Control: trailer shows the Rust test can fail"
        ),
        Cover::KillsNone { controlled: false } => format!(
            "port-cover: UNCHECKED {rust} (from {ts}): the TypeScript test failed under none of \
             the {on_lines} mutant(s) on its lines, so add a Control: trailer for {}, showing it \
             fails on a hand-made break",
            port.to.path
        ),
        Cover::NoMutants => format!(
            "port-cover: refused: {rust} (from {ts}): no viable mutant was on the lines the \
             TypeScript test ran, so nothing checked the port"
        ),
    }
}

/// Each test's status in a vitest JSON report, by its file relative to `root` and its title,
/// its describes and name joined by ` › `.
#[must_use]
pub fn vitest_statuses(report: &Value, root: &str) -> BTreeMap<(String, String), String> {
    let mut statuses = BTreeMap::new();
    for file in report
        .get("testResults")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(path) = file
            .get("name")
            .and_then(Value::as_str)
            .and_then(|n| n.strip_prefix(root))
        else {
            continue;
        };
        let path = path.trim_start_matches('/');
        for t in file
            .get("assertionResults")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let (Some(title), Some(status)) = (
                t.get("title").and_then(Value::as_str),
                t.get("status").and_then(Value::as_str),
            ) else {
                continue;
            };
            statuses.insert((path.to_owned(), title.to_owned()), status.to_owned());
        }
    }
    statuses
}

/// How many tests but `key` a run's `statuses` say ran.
#[must_use]
pub fn others_run(statuses: &Statuses, key: &(String, String)) -> usize {
    statuses
        .iter()
        .filter(|(k, v)| *k != key && !SKIPPED.contains(&v.as_str()))
        .count()
}

/// vitest's `-t` pattern for the test titled `title`, as falsify names one: its own title, not
/// its describes'. vitest matches it against the describes' titles and its own joined, so it
/// matches any test whose name ends in `title`; the coverage run checks that only one ran.
#[must_use]
pub fn name_pattern(title: &str) -> String {
    let mut pattern = String::from("(^| )");
    for c in title.chars() {
        if "\\^$.|?*+()[]{}/".contains(c) {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern.push('$');
    pattern
}

/// The script put where the suite runs `binary`: it sets the profile path to `profiles` and
/// execs `cover`, the coverage build. The holder's runs as `cover` itself, keeping its file name,
/// so the name the kernel keeps for it is the holder's. The CLI looks for programs beside itself,
/// so its runs as a copy of `cover` in the folder of the script, wherever a test copied it.
#[must_use]
pub fn wrapper(shape: Shape, cover: &Path, profiles: &Path) -> String {
    let quote = |p: &Path| format!("'{}'", p.to_string_lossy().replace('\'', r"'\''"));
    let profile = format!(
        "LLVM_PROFILE_FILE={}",
        quote(&profiles.join("%c%p.profraw"))
    );
    match shape {
        Shape::Holder => format!("#!/bin/sh\n{profile} exec {} \"$@\"\n", quote(cover)),
        Shape::Cli => format!(
            "#!/bin/sh\n\
             copy=\"$(dirname -- \"$0\")/.port-cover-bazhen\"\n\
             [ -x \"$copy\" ] || {{ cp -- {} \"$copy.$$\" && mv -f -- \"$copy.$$\" \"$copy\"; }} \
             || exit 127\n\
             {profile} exec \"$copy\" \"$@\"\n",
            quote(cover)
        ),
    }
}

/// Runs port-cover on the branch checked out where it runs: the exit, 0 when every pair holds.
///
/// # Errors
///
/// What kept it from checking the pairs.
pub fn check_branch(rail_root: &Path, env: &Env, base: Option<&str>) -> Result<u8, Unjudged> {
    stop_on_signals()?;
    let env = from_root(env)?;
    let here = std::env::current_dir()?;
    let top = PathBuf::from(git(&["rev-parse", "--show-toplevel"], &here, &env)?.trim_end());
    let head = git(&["rev-parse", "--verify", "HEAD^{commit}"], &top, &env)?
        .trim_end()
        .to_owned();
    let Some(base) = merge_base(&top, &env, base) else {
        tell(&format!(
            "port-cover: no merge base between HEAD and {}. Pass --base <ref>.",
            base.unwrap_or("origin/main or main")
        ));
        return Ok(2);
    };
    let repo = Repo::new(
        top.clone(),
        rail_root,
        env.clone(),
        base.clone(),
        head.clone(),
    );
    let messages = branch_messages(&repo)?;
    if ported_trailers(&messages).is_empty() {
        tell("port-cover: no Ported: trailer on the branch, so nothing to check.");
        return Ok(0);
    }
    sweep_stale(&top, &env)?;
    let ports = branch_ports(&repo, &serve_reader(rail_root, &top, &env)?)?;
    if !ports.refused.is_empty() {
        for (trailer, why) in &ports.refused {
            tell(&format!(
                "port-cover: refused: Ported: {trailer} doesn't apply ({why}), so the port it \
                 claims is unchecked. Correct the trailer, or drop it."
            ));
        }
        return Ok(1);
    }
    if ports.ports.is_empty() {
        tell("port-cover: refused: no Ported: trailer on the branch reads as a pair.");
        return Ok(1);
    }
    let refusals: Vec<String> = ports.ports.iter().filter_map(pair_refusal).collect();
    if !refusals.is_empty() {
        for why in refusals {
            tell(&format!("port-cover: refused: {why}."));
        }
        return Ok(1);
    }
    let branch = Branch {
        top,
        rail_root: rail_root.to_owned(),
        base,
        head,
        env,
        ports: Vec::new(),
    };
    Checked::new(&repo, &branch, ports.ports, messages)?.run()
}

/// A run over the branch's pairs: a worktree at HEAD for the Rust tests and one at the base for
/// the TypeScript tests.
struct Checked<'a> {
    repo: &'a Repo<'a>,
    rust: Runner<'a>,
    base: Runner<'a>,
    ports: Vec<Port>,
    messages: String,
    shapes: BTreeSet<Shape>,
    cap_ms: u64,
    _worktrees: [Worktree; 2],
}

impl<'a> Checked<'a> {
    fn new(
        repo: &'a Repo<'a>,
        branch: &'a Branch,
        ports: Vec<Port>,
        messages: String,
    ) -> Result<Self, Unjudged> {
        let timeout_ms = run_timeout_ms(&branch.env)?;
        let head_dir = fresh_dir(&branch.env);
        let base_dir = fresh_dir(&branch.env);
        for dir in [&head_dir, &base_dir] {
            if let Some(refused) = cargo_config_refused(dir, &branch.env, "checks the ports") {
                return Err(refused);
            }
        }
        let head_tree = Worktree::add(&branch.top, &branch.env, &head_dir, &branch.head)?;
        let base_tree = Worktree::add(&branch.top, &branch.env, &base_dir, &branch.base)?;
        let timeout_set = branch
            .env
            .get(&OsString::from(TIMEOUT_VAR))
            .is_some_and(|value| !value.is_empty());
        let runner = |dir: &Path| Runner {
            branch,
            dir: dir.to_owned(),
            timeout_ms,
            timeout_set,
        };
        let shapes = ports
            .iter()
            .filter_map(|p| shape_of(&p.from.file).ok())
            .collect();
        Ok(Self {
            repo,
            rust: runner(&head_tree.dir),
            base: runner(&base_tree.dir),
            ports,
            messages,
            shapes,
            cap_ms: timeout_from(&branch.env, VITEST_TIMEOUT_VAR, VITEST_TIMEOUT_MS)?,
            _worktrees: [head_tree, base_tree],
        })
    }

    fn run(&self) -> Result<u8, Unjudged> {
        let Some(targets) = self.rust_tests_at_head()? else {
            return Ok(1);
        };
        if !self.test_only()? {
            return Ok(1);
        }
        let started = Instant::now();
        install(self.repo, &self.base.dir)?;
        if let Err(said) = self.built(false)? {
            tell(&format!(
                "port-cover: the build failed at the base:\n{said}"
            ));
            return Ok(1);
        }
        let Some(covered) = self.coverage()? else {
            return Ok(1);
        };
        tell(&format!(
            "port-cover: coverage of {} TypeScript test(s) took {} s",
            self.ports.len(),
            started.elapsed().as_secs()
        ));
        let unmutated_limits =
            Limits::unmutated(self.rust.timeout_ms.saturating_mul(UNMUTATED_RUN_SCALE));
        let Some(Both {
            passed: unmutated,
            took,
            rust_took,
        }) = self.both_runs(&targets, &unmutated_limits)?
        else {
            return Ok(1);
        };
        let limits = self.mutant_limits(&took, rust_took);
        let failing = self.failing(&unmutated);
        if !failing.is_empty() {
            for line in failing {
                tell(&line);
            }
            return Ok(1);
        }
        let listing = self.mutants(&covered)?;
        let (mutants, on_lines) = on_lines(&listing, &covered);
        let chosen = sampled(&on_lines, self.ports.len(), MUTANTS_PER_PAIR, MAX_MUTANTS);
        let test_code = self.test_code()?;
        let mut tallies = vec![Tally::default(); self.ports.len()];
        for (n, name) in chosen.iter().enumerate() {
            let (Some(mutant), Some(on)) = (mutants.get(name), on_lines.get(name)) else {
                continue;
            };
            let start = Instant::now();
            let ran = self.under(mutant, (&targets, &limits), &test_code)?;
            tell(&format!(
                "port-cover: mutant {}/{} ({name}) took {} s{}",
                n + 1,
                chosen.len(),
                start.elapsed().as_secs(),
                if ran.is_none() {
                    ": unviable, not counted"
                } else {
                    ""
                }
            ));
            let Some(ran) = ran else { continue };
            for (i, (tally, (ts, rust))) in tallies.iter_mut().zip(ran).enumerate() {
                tally.on += usize::from(on.contains(&i));
                if !ts {
                    tally.ts.insert(name.clone());
                }
                if !rust {
                    tally.rust.insert(name.clone());
                }
            }
        }
        let mut held = true;
        for (port, tally) in self.ports.iter().zip(&tallies) {
            let controlled =
                uncontrolled_rust_tests(&[port.to.path.as_str()], &self.messages).is_empty();
            let verdict = cover(&tally.ts, &tally.rust, controlled, tally.on);
            held &= verdict.holds();
            tell(&cover_line(port, &verdict, tally.on));
        }
        tell(&format!(
            "port-cover: {} mutant(s) run in {} s",
            chosen.len(),
            started.elapsed().as_secs()
        ));
        Ok(u8::from(!held))
    }

    /// The Rust tests' targets, as nextest lists them at HEAD, or `None`, said, when a pair's
    /// Rust test isn't one.
    fn rust_tests_at_head(&self) -> Result<Option<BTreeMap<String, String>>, Unjudged> {
        let Some(listed) = self.rust.list_tests()? else {
            return Err(Unjudged::Refused(format!(
                "port-cover: `cargo-nextest nextest list` failed at HEAD. Run `make test-rust` \
                 to see why; if cargo-nextest is missing, install it: {}",
                install_command(self.repo.rail_root, "cargo-nextest")
            )));
        };
        let at_head: BTreeSet<String> = rust_test_ids(&listed)
            .map_err(|e| Unjudged::Refused(e.to_string()))?
            .into_iter()
            .collect();
        let missing: Vec<&Port> = self
            .ports
            .iter()
            .filter(|p| !at_head.contains(&p.to.key()))
            .collect();
        for p in &missing {
            tell(&format!(
                "port-cover: refused: {} › {} isn't a Rust test at HEAD.",
                p.to.target, p.to.path
            ));
        }
        if !missing.is_empty() {
            return Ok(None);
        }
        libtest_targets(&listed)
            .map(Some)
            .map_err(|e| Unjudged::Refused(e.to_string()))
    }

    /// Whether the branch changed no source a ported binary is built from, which it says.
    fn test_only(&self) -> Result<bool, Unjudged> {
        let mut command = self.rust.capped();
        command.args(["--memory", RUN_MEMORY, "--time", LIST_TIME, "--"]);
        command.args([
            "cargo",
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--locked",
        ]);
        let (ok, out, _) = self.rust.capture(
            command,
            step_env(&self.repo.env),
            "port-cover-metadata.json",
            None,
        )?;
        let metadata: Value = serde_json::from_str(&out)
            .ok()
            .filter(|_| ok)
            .ok_or_else(|| Unjudged::Refused("port-cover: `cargo metadata` failed".to_owned()))?;
        let root = self.rust.dir.to_string_lossy().into_owned();
        let crates: BTreeSet<String> = self
            .shapes
            .iter()
            .flat_map(|s| s.built().iter())
            .flat_map(|p| built_from(&metadata, p, &root))
            .collect();
        let range = format!("{}..{}", self.repo.base, self.repo.head);
        let changed = self.repo.git(&["diff", "--name-only", &range])?;
        let changed: Vec<&str> = changed.lines().filter(|l| !l.is_empty()).collect();
        let wrong = not_test_only(&changed, &crates);
        for path in &wrong {
            tell(&format!(
                "port-cover: refused: the branch changes {path}, which a ported test's binary is \
                 built from, so the base and HEAD don't build the same code: a port changes tests \
                 only."
            ));
        }
        Ok(wrong.is_empty())
    }

    /// Builds what the suites run, at the base, for coverage into a folder of its own when
    /// `cover`: what the build said when it failed.
    fn built(&self, cover: bool) -> Result<Result<(), String>, Unjudged> {
        let mut env = step_env(&self.repo.env);
        let target = self
            .base
            .dir
            .join(if cover { COVER_TARGET } else { "target" });
        env.insert("CARGO_TARGET_DIR".into(), target.into_os_string());
        if cover {
            // Cargo reads CARGO_ENCODED_RUSTFLAGS before RUSTFLAGS, so a caller's would win.
            env.insert("RUSTFLAGS".into(), COVER_FLAGS.into());
            env.insert(
                "CARGO_ENCODED_RUSTFLAGS".into(),
                COVER_FLAGS.replace(' ', "\x1f").into(),
            );
        }
        let mut args: Vec<&OsStr> = ["cargo", "build", "--quiet", "--locked"]
            .iter()
            .map(OsStr::new)
            .collect();
        for shape in &self.shapes {
            for package in shape.built() {
                args.extend([OsStr::new("-p"), OsStr::new(package)]);
            }
        }
        let log = if cover {
            "port-cover-build-cover.log"
        } else {
            "port-cover-build.log"
        };
        let ran = self
            .repo
            .logged(&self.base.dir, &args, log, BUILD_TIMEOUT_MS, &env, false)?;
        Ok(if ran.ok { Ok(()) } else { Err(ran.said) })
    }

    /// The base worktree's path, and the path it resolves to where that differs: a tool may
    /// name a file by either.
    fn base_roots(&self) -> Vec<String> {
        let mut roots = vec![self.base.dir.to_string_lossy().into_owned()];
        if let Ok(real) = fs::canonicalize(&self.base.dir) {
            let real = real.to_string_lossy().into_owned();
            if !roots.contains(&real) {
                roots.push(real);
            }
        }
        roots
    }

    /// The LLVM tool `name` of the toolchain the base pins.
    fn llvm_tool(&self, name: &str) -> Result<PathBuf, Unjudged> {
        let rustc = |args: &[&str]| -> Result<String, Unjudged> {
            let out = Command::new("rustc")
                .args(args)
                .current_dir(&self.base.dir)
                .env_clear()
                .envs(step_env(&self.repo.env))
                .output()?;
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        };
        let sysroot = rustc(&["--print", "sysroot"])?;
        let host = rustc(&["-vV"])?
            .lines()
            .find_map(|l| l.strip_prefix("host: ").map(str::to_owned))
            .unwrap_or_default();
        let tool = Path::new(sysroot.trim())
            .join("lib/rustlib")
            .join(host)
            .join("bin")
            .join(name);
        if tool.is_file() {
            Ok(tool)
        } else {
            Err(Unjudged::Refused(format!(
                "port-cover: no {}: run `rustup component add llvm-tools`.",
                tool.display()
            )))
        }
    }

    /// Where the suite of `shape` runs its binary, at the base, and the environment that says so.
    fn run_at(&self, shape: Shape) -> PathBuf {
        match shape {
            Shape::Holder => self.base.dir.join("target/debug/bazhen-holder"),
            Shape::Cli => self.base.dir.join("target/debug/bazhen"),
        }
    }

    fn vitest_env(&self, cli: &Path) -> Env {
        let mut env = step_env(&self.repo.env);
        env.insert("BAZHEN_CLI".into(), cli.as_os_str().to_owned());
        env
    }

    /// Runs `files` of `shape`'s suite at the base, only the test named `pattern` if given: each
    /// test's status, or `None` when vitest wrote no report.
    fn vitest(
        &self,
        shape: Shape,
        files: &[&str],
        pattern: Option<&str>,
        cli: &Path,
        label: &str,
    ) -> Result<Option<Statuses>, Unjudged> {
        let report = self.base.dir.join(format!("port-cover-{label}.json"));
        let _ = fs::remove_file(&report);
        let mut output = OsString::from("--outputFile=");
        output.push(&report);
        let words = [
            "pnpm",
            "exec",
            "vitest",
            "run",
            "--project",
            shape.project(),
        ];
        let mut args: Vec<&OsStr> = words.iter().map(OsStr::new).collect();
        args.extend(files.iter().map(OsStr::new));
        if let Some(pattern) = pattern {
            args.extend([OsStr::new("-t"), OsStr::new(pattern)]);
        }
        args.extend([OsStr::new("--reporter=json"), output.as_os_str()]);
        self.repo.logged(
            &self.base.dir,
            &args,
            &format!("port-cover-{label}.log"),
            self.cap_ms,
            &self.vitest_env(cli),
            true,
        )?;
        Ok(fs::read_to_string(&report)
            .ok()
            .and_then(|r| serde_json::from_str::<Value>(&r).ok())
            .map(|r| {
                self.base_roots()
                    .iter()
                    .flat_map(|root| vitest_statuses(&r, root))
                    .collect()
            }))
    }

    /// The lines each pair's TypeScript test runs, by file, or `None`, said, when one couldn't
    /// be read.
    fn coverage(&self) -> Result<Option<Vec<Lines>>, Unjudged> {
        if let Err(said) = self.built(true)? {
            tell(&format!(
                "port-cover: the build for coverage failed at the base:\n{said}"
            ));
            return Ok(None);
        }
        let profdata = self.llvm_tool("llvm-profdata")?;
        let llvm_cov = self.llvm_tool("llvm-cov")?;
        let mut all = Vec::new();
        for (i, port) in self.ports.iter().enumerate() {
            let shape = shape_of(&port.from.file).map_err(Unjudged::Refused)?;
            let cover = self
                .base
                .dir
                .join(COVER_TARGET)
                .join("debug")
                .join(match shape {
                    Shape::Holder => "bazhen-holder",
                    Shape::Cli => "bazhen",
                });
            let profiles = self.base.dir.join(format!("port-cover-profiles/{i}"));
            fs::create_dir_all(&profiles)?;
            let script = self.base.dir.join(format!("port-cover-wrapper-{i}"));
            fs::write(&script, wrapper(shape, &cover, &profiles))?;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
            // The holder suite runs the path Cargo builds to; the real one is put back after.
            let real = self.run_at(Shape::Holder);
            let aside = real.with_extension("port-cover-real");
            if shape == Shape::Holder {
                fs::rename(&real, &aside)?;
                fs::copy(&script, &real)?;
            }
            let ran = self.vitest(
                shape,
                &[&port.from.file],
                Some(&name_pattern(&port.from.title)),
                &script,
                &format!("cover-{i}"),
            );
            if shape == Shape::Holder {
                fs::rename(&aside, &real)?;
            }
            let key = (port.from.file.clone(), port.from.title.clone());
            let ran = ran?;
            let others = ran.as_ref().map_or(0, |s| others_run(s, &key));
            if others > 0 {
                tell(&format!(
                    "port-cover: refused: {} other tests ran with {} › {}, whose names end as \
                     its does, so the lines it runs alone are unknown.",
                    others, port.from.file, port.from.title
                ));
                return Ok(None);
            }
            let status = ran.and_then(|s| s.get(&key).cloned());
            if status.as_deref() != Some("passed") {
                tell(&format!(
                    "port-cover: refused: {} › {} didn't pass against the coverage build at the \
                     base ({}), so the lines it runs are unknown.",
                    port.from.file,
                    port.from.title,
                    status.as_deref().unwrap_or("not run")
                ));
                return Ok(None);
            }
            let Some(lines) =
                self.profile_lines(port, &profiles, &cover, (&profdata, &llvm_cov))?
            else {
                return Ok(None);
            };
            all.push(lines);
        }
        Ok(Some(all))
    }

    /// The lines `port`'s TypeScript test ran, from the profiles it left in `profiles`, of the
    /// coverage build `cover`; `None`, said, when it left none or ran no line of the code.
    fn profile_lines(
        &self,
        port: &Port,
        profiles: &Path,
        cover: &Path,
        (profdata, llvm_cov): (&Path, &Path),
    ) -> Result<Option<Lines>, Unjudged> {
        let written: Vec<PathBuf> = fs::read_dir(profiles)?
            .map(|e| e.map(|e| e.path()))
            .collect::<Result<_, _>>()?;
        if written.is_empty() {
            tell(&format!(
                "port-cover: refused: {} › {} left no coverage profile, so the lines it runs \
                 are unknown.",
                port.from.file, port.from.title
            ));
            return Ok(None);
        }
        let merged = profiles.join("merged.profdata");
        let ok = Command::new(profdata)
            .args(["merge", "-sparse", "-o"])
            .arg(&merged)
            .args(&written)
            .status()?
            .success();
        let lcov = Command::new(llvm_cov)
            .args(["export", "-format=lcov", "-instr-profile"])
            .arg(&merged)
            .arg(cover)
            .output()?;
        if !ok || !lcov.status.success() {
            return Err(Unjudged::Refused(format!(
                "port-cover: couldn't read the profiles of {} › {}",
                port.from.file, port.from.title
            )));
        }
        let lcov = String::from_utf8_lossy(&lcov.stdout);
        let mut lines: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
        for root in self.base_roots() {
            for (file, covered) in covered_lines(&lcov, &root) {
                lines.entry(file).or_default().extend(covered);
            }
        }
        if lines.values().all(BTreeSet::is_empty) {
            tell(&format!(
                "port-cover: refused: {} › {} ran no line of the code it ports, so there is \
                 nothing to mutate.",
                port.from.file, port.from.title
            ));
            return Ok(None);
        }
        Ok(Some(lines))
    }

    /// The mutants cargo-mutants lists in the files the TypeScript tests ran, at HEAD.
    fn mutants(&self, covered: &[Lines]) -> Result<Value, Unjudged> {
        let files: BTreeSet<&String> = covered.iter().flat_map(BTreeMap::keys).collect();
        if files.is_empty() {
            return Ok(Value::Array(Vec::new()));
        }
        let mut command = self.rust.capped();
        command.args(["--memory", RUN_MEMORY, "--time", LIST_TIME, "--"]);
        command.args([
            "cargo-mutants",
            "mutants",
            "--list",
            "--json",
            "--no-config",
            "--workspace",
        ]);
        for file in files {
            command.args(["--file", file]);
        }
        let (ok, out, _) = self.rust.capture(
            command,
            crate::rust_half::cargo_env(&self.rust.branch.top, &self.repo.env),
            "port-cover-mutants.json",
            None,
        )?;
        let listing = mutant_listing(&out).ok().filter(|_| ok).ok_or_else(|| {
            Unjudged::Refused(format!(
                "port-cover: `cargo-mutants mutants --list` failed; if cargo-mutants is \
                 missing, install it: {}",
                install_command(self.repo.rail_root, "cargo-mutants")
            ))
        })?;
        Ok(listing)
    }

    /// Both runs as the worktrees stand, the Rust one within `limits`; `None`, said, when either
    /// couldn't be read.
    /// Each test's status in a run of the pairs' TypeScript files at the base, as it stands;
    /// `None`, said, when vitest wrote no report.
    fn ts_statuses(&self) -> Result<Option<Statuses>, Unjudged> {
        let cli = self.run_at(Shape::Cli);
        let mut ts = Statuses::new();
        for shape in &self.shapes {
            let files: BTreeSet<&str> = self
                .ports
                .iter()
                .filter(|p| shape_of(&p.from.file).ok() == Some(*shape))
                .map(|p| p.from.file.as_str())
                .collect();
            let files: Vec<&str> = files.into_iter().collect();
            let Some(statuses) = self.vitest(*shape, &files, None, &cli, "run")? else {
                tell("port-cover: vitest wrote no report at the base.");
                return Ok(None);
            };
            ts.extend(statuses);
        }
        Ok(Some(ts))
    }

    /// The pairs' Rust tests that failed on an assertion of their own in a run at HEAD as it
    /// stands, by key, as falsify counts a kill; `None`, said, when the run can't say: it was
    /// ended at its time or memory limit, or a test has no result or was ended at its own limit.
    fn rust_failures(
        &self,
        tests: &[RustTest],
        (targets, limits): (&BTreeMap<String, String>, &Limits),
        is_test: &dyn Fn(&str, usize) -> bool,
    ) -> Result<Option<BTreeSet<String>>, Unjudged> {
        let ran = self.rust.run_tests(&Scope::Workspace, tests, limits)?;
        let events = test_events(&ran.out, targets);
        let unsure = if ran.timed_out {
            Some("was ended at its time limit".to_owned())
        } else if ran.memory_killed {
            Some("was ended at its memory limit".to_owned())
        } else {
            tests
                .iter()
                .find_map(|t| match events.iter().find(|e| e.test == t.key()) {
                    None => Some(format!("left no result for {}", t.key())),
                    Some(e) if e.timed_out() => Some(format!("ended {} at its limit", t.key())),
                    Some(_) => None,
                })
        };
        if let Some(why) = unsure {
            tell(&format!(
                "port-cover: the Rust run {why}, so it can't say what failed."
            ));
            return Ok(None);
        }
        Ok(Some(
            events
                .iter()
                .filter(|e| failed_on_assertion(e, is_test))
                .map(|e| e.test.clone())
                .collect(),
        ))
    }

    fn both_runs(
        &self,
        targets: &BTreeMap<String, String>,
        limits: &Limits,
    ) -> Result<Option<Both>, Unjudged> {
        let Some(ts) = self.ts_statuses()? else {
            return Ok(None);
        };
        let tests: Vec<RustTest> = self.ports.iter().map(|p| p.to.clone()).collect();
        let started = Instant::now();
        let ran = self.rust.run_tests(&Scope::Workspace, &tests, limits)?;
        let rust_took = started.elapsed();
        let events = test_events(&ran.out, targets);
        let passed = passing(&events);
        Ok(Some(Both {
            passed: self
                .ports
                .iter()
                .map(|p| {
                    let key = (p.from.file.clone(), p.from.title.clone());
                    (
                        ts.get(&key).map(String::as_str) == Some("passed"),
                        passed(&p.to),
                    )
                })
                .collect(),
            took: events
                .iter()
                .filter(|e| e.event == "ok")
                .filter_map(|e| Some((e.test.clone(), e.exec_time?)))
                .collect(),
            rust_took,
        }))
    }

    /// Falsify's own limits under a mutant: the run's from how long the unmutated one took,
    /// `rust_took`, each test's from its own time in it, as `took` has it.
    fn mutant_limits(&self, took: &BTreeMap<String, Duration>, rust_took: Duration) -> Limits {
        Limits::under_mutants(
            if self.rust.timeout_set {
                self.rust.timeout_ms
            } else {
                mutant_run_ms(self.rust.timeout_ms, rust_took)
            },
            &self
                .ports
                .iter()
                .map(|p| (p.to.clone(), took.get(&p.to.key()).copied()))
                .collect::<Vec<_>>(),
        )
    }

    /// A refusal for each side of a pair that failed with no mutant, as `unmutated` has them.
    fn failing(&self, unmutated: &[(bool, bool)]) -> Vec<String> {
        self.ports
            .iter()
            .zip(unmutated)
            .filter(|(_, (ts, rust))| !ts || !rust)
            .map(|(p, (ts, _))| {
                let (side, name) = if *ts {
                    ("Rust test", format!("{} › {}", p.to.target, p.to.path))
                } else {
                    (
                        "TypeScript test",
                        format!("{} › {}", p.from.file, p.from.title),
                    )
                };
                format!("port-cover: refused: the {side} {name} fails with no mutant applied.")
            })
            .collect()
    }

    /// Both runs under `mutant`, applied at the base and at HEAD; `None` when it doesn't build at
    /// the base, or didn't apply.
    ///
    /// The Rust side is judged as falsify judges a kill: a test failed under the mutant only when
    /// it failed on an assertion in test code, again in a second run, and passes once the mutant
    /// is undone. A run that can't say what failed leaves the mutant unviable.
    fn under(
        &self,
        mutant: &Mutant,
        (targets, limits): (&BTreeMap<String, String>, &Limits),
        test_code: &TestCode,
    ) -> Result<Option<Vec<(bool, bool)>>, Unjudged> {
        let original = unmutate(&mutant.patch, &mutant.file);
        let is_test = |f: &str, l: usize| test_code.holds(&original, f, l);
        let tests: Vec<RustTest> = self.ports.iter().map(|p| p.to.clone()).collect();
        let mut ran = None;
        let applied = self.rust.with_mutant(mutant, || {
            self.base.with_mutant(mutant, || {
                if self.built(false)?.is_err() {
                    return Ok(());
                }
                let Some(ts) = self.ts_statuses()? else {
                    return Ok(());
                };
                let Some(first) = self.rust_failures(&tests, (targets, limits), &is_test)? else {
                    return Ok(());
                };
                // Once more, so a test that fails now and then isn't credited to this mutant.
                let again: Vec<RustTest> = tests
                    .iter()
                    .filter(|t| first.contains(&t.key()))
                    .cloned()
                    .collect();
                let confirmed = if again.is_empty() {
                    first
                } else {
                    let Some(second) = self.rust_failures(&again, (targets, limits), &is_test)?
                    else {
                        return Ok(());
                    };
                    second
                };
                ran = Some((ts, confirmed));
                Ok(())
            })?;
            Ok(())
        })?;
        let Some((ts, mut killed)) = ran.filter(|_| applied) else {
            return Ok(None);
        };
        if !killed.is_empty() {
            // And with the mutant undone: a test that fails then too failed for another reason.
            let undone: Vec<RustTest> = tests
                .iter()
                .filter(|t| killed.contains(&t.key()))
                .cloned()
                .collect();
            let recheck = self.rust.run_tests(&Scope::Workspace, &undone, limits)?;
            let passes = passing(&test_events(&recheck.out, targets));
            killed.retain(|key| undone.iter().any(|t| t.key() == *key && passes(t)));
        }
        Ok(Some(
            self.ports
                .iter()
                .map(|p| {
                    let key = (p.from.file.clone(), p.from.title.clone());
                    (
                        ts.get(&key).map(String::as_str) == Some("passed"),
                        !killed.contains(&p.to.key()),
                    )
                })
                .collect(),
        ))
    }

    /// The Rust sources at HEAD, as falsify reads them to tell test code from the rest.
    fn test_code(&self) -> Result<TestCode, Unjudged> {
        let mut sources = BTreeMap::new();
        let dir = &self.rust.dir;
        for file in git(&["ls-files", "--", "crates/*.rs"], dir, &self.repo.env)?.lines() {
            if !file.is_empty() {
                sources.insert(file.to_owned(), fs::read_to_string(dir.join(file))?);
            }
        }
        Ok(TestCode::new(&sources))
    }
}

/// What one pass of both runs found.
struct Both {
    /// Whether each pair's TypeScript and Rust test passed.
    passed: Vec<(bool, bool)>,
    /// How long each Rust test that passed took, by its key.
    took: BTreeMap<String, Duration>,
    /// How long the Rust run took, build included.
    rust_took: Duration,
}

/// Each mutant by name, and the pairs whose TypeScript test ran a line it is on.
fn on_lines(
    listing: &Value,
    covered: &[Lines],
) -> (BTreeMap<String, Mutant>, BTreeMap<String, BTreeSet<usize>>) {
    let spans = mutant_spans(listing);
    let mutants: BTreeMap<String, Mutant> = parse_mutants(listing)
        .unwrap_or_default()
        .into_iter()
        .map(|m| (m.name.clone(), m))
        .collect();
    let mut on = BTreeMap::new();
    for (name, (file, first, last)) in spans {
        let pairs: BTreeSet<usize> = covered
            .iter()
            .enumerate()
            .filter(|(_, lines)| {
                lines
                    .get(&file)
                    .is_some_and(|l| l.range(first..=last).next().is_some())
            })
            .map(|(i, _)| i)
            .collect();
        if !pairs.is_empty() && mutants.contains_key(&name) {
            on.insert(name, pairs);
        }
    }
    (mutants, on)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::new_tests::TestRef;

    fn port(file: &str, title: &str, target: &str, path: &str) -> Port {
        Port {
            trailer: String::new(),
            from: TestRef::new(file, title),
            to: RustTest {
                target: target.to_owned(),
                path: path.to_owned(),
            },
        }
    }

    #[test]
    fn checks_holder_and_cli_ports_against_their_crate_and_refuses_api_ports_until_r10() {
        let refusals = [
            port(
                "tests/holder/a.test.ts",
                "t",
                "bazhen-holder::holder",
                "m::t",
            ),
            port("tests/cli/a.test.ts", "t", "bazhen", "m::t"),
            port("tests/cli/a.test.ts", "t", "bazhen::bin/bazhen", "m::t"),
            port("tests/holder/a.test.ts", "t", "bazhen", "m::t"),
            port("tests/api/a.test.ts", "t", "bazhen-daemon", "m::t"),
            port("packages/x/src/a.test.ts", "t", "bazhen", "m::t"),
        ]
        .map(|p| pair_refusal(&p).map(|why| why.split(',').next().unwrap_or_default().to_owned()));
        assert_eq!(
            refusals,
            [
                None,
                None,
                None,
                Some("bazhen › m::t is in bazhen".to_owned()),
                Some("tests/api/a.test.ts is an api test".to_owned()),
                Some("packages/x/src/a.test.ts isn't a tests/holder or tests/cli test".to_owned()),
            ]
        );
    }

    #[test]
    fn takes_a_branch_as_a_port_only_when_it_changes_no_source_the_binary_is_built_from() {
        let metadata = json!({ "packages": [
            { "name": "bazhen-holder", "manifest_path": "/w/crates/bazhen-holder/Cargo.toml",
              "dependencies": [
                { "name": "bazhen-holder-proto", "path": "/w/crates/bazhen-holder-proto" },
                { "name": "bazhen-test-signal", "path": "/w/crates/bazhen-test-signal",
                  "kind": "dev" },
                { "name": "rustix" } ] },
            { "name": "bazhen-holder-proto",
              "manifest_path": "/w/crates/bazhen-holder-proto/Cargo.toml", "dependencies": [] },
            { "name": "bazhen-test-signal",
              "manifest_path": "/w/crates/bazhen-test-signal/Cargo.toml", "dependencies": [] },
        ]});
        let crates = built_from(&metadata, "bazhen-holder", "/w");
        assert_eq!(
            crates.iter().map(String::as_str).collect::<Vec<_>>(),
            ["crates/bazhen-holder", "crates/bazhen-holder-proto"]
        );
        let changed = [
            "crates/bazhen-holder/tests/ported.rs",
            "crates/bazhen-holder/src/lib.rs",
            "crates/bazhen-holder-proto/src/frame.rs",
            "crates/bazhen-test-signal/src/lib.rs",
            "crates/bazhen-holder-protocol/src/x.rs",
            "Cargo.lock",
            ".cargo/config.toml",
            "tests/holder/gone.test.ts",
        ];
        assert_eq!(
            not_test_only(&changed, &crates),
            [
                "crates/bazhen-holder/src/lib.rs",
                "crates/bazhen-holder-proto/src/frame.rs",
                "Cargo.lock",
                ".cargo/config.toml",
            ]
        );
    }

    #[test]
    fn reads_the_lines_a_profile_ran_in_the_worktree_s_files_only() {
        let lcov = "SF:/w/crates/a/src/lib.rs\nDA:3,1\nDA:4,0\nDA:9,12\nend_of_record\n\
                    SF:/rustc/library/std/src/x.rs\nDA:1,5\nend_of_record\n\
                    SF:/w/crates/b/src/main.rs\nDA:2,0\nend_of_record\n";
        let covered = covered_lines(lcov, "/w");
        assert_eq!(
            covered
                .iter()
                .map(|(f, l)| (f.as_str(), l.iter().copied().collect::<Vec<_>>()))
                .collect::<Vec<_>>(),
            [("crates/a/src/lib.rs", vec![3, 9])]
        );
    }

    #[test]
    fn samples_the_same_mutants_each_run_until_each_pair_has_its_share_or_the_cap() {
        let on: BTreeMap<String, BTreeSet<usize>> = (0..12)
            .map(|n| (format!("m{n}"), BTreeSet::from([n % 2])))
            .chain([("both".to_owned(), BTreeSet::from([0, 1]))])
            .collect();
        let taken = sampled(&on, 2, 3, 30);
        let given = |pair: usize| taken.iter().filter(|m| on[*m].contains(&pair)).count();
        assert_eq!(
            (
                taken == sampled(&on, 2, 3, 30),
                given(0) >= 3,
                given(1) >= 3,
                taken.len() <= 6
            ),
            (true, true, true, true)
        );
        assert_eq!(sampled(&on, 2, 3, 2).len(), 2);
        // A pair no mutant is on takes none past the others' share.
        assert_eq!(sampled(&on, 3, 3, 30), taken);
    }

    #[test]
    fn holds_a_pair_only_when_the_rust_test_fails_under_each_mutant_the_typescript_test_did() {
        let set = |names: &[&str]| {
            names
                .iter()
                .map(|n| (*n).to_owned())
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(
            [
                cover(&set(&["a", "b"]), &set(&["a", "b", "c"]), false, 3),
                cover(&set(&["a", "b"]), &set(&["a"]), true, 3),
                cover(&set(&[]), &set(&["a"]), false, 3),
                cover(&set(&[]), &set(&[]), true, 3),
                cover(&set(&[]), &set(&[]), true, 0),
                cover(&set(&["a"]), &set(&["a"]), true, 0),
            ]
            .map(|c| (c.holds(), c)),
            [
                (true, Cover::Covered(set(&["a", "b"]))),
                (false, Cover::Missed(set(&["b"]))),
                (false, Cover::KillsNone { controlled: false }),
                (true, Cover::KillsNone { controlled: true }),
                (false, Cover::NoMutants),
                (false, Cover::NoMutants),
            ]
        );
    }

    #[test]
    fn reads_each_test_s_status_by_file_and_title_and_names_one_exactly_for_vitest() {
        let report = json!({ "testResults": [{ "name": "/w/tests/holder/a.test.ts",
            "assertionResults": [
                { "ancestorTitles": ["holder", "streams"], "title": "keeps (all) bytes",
                  "status": "passed" },
                { "ancestorTitles": [], "title": "ends", "status": "failed" } ] }]});
        assert_eq!(
            vitest_statuses(&report, "/w"),
            BTreeMap::from([
                (
                    (
                        "tests/holder/a.test.ts".to_owned(),
                        "keeps (all) bytes".to_owned()
                    ),
                    "passed".to_owned()
                ),
                (
                    ("tests/holder/a.test.ts".to_owned(), "ends".to_owned()),
                    "failed".to_owned()
                ),
            ])
        );
        assert_eq!(
            name_pattern("keeps (all) bytes"),
            r"(^| )keeps \(all\) bytes$"
        );
    }

    #[test]
    fn counts_the_tests_but_one_that_a_run_ran_whatever_became_of_them() {
        let key = |t: &str| ("a.test.ts".to_owned(), t.to_owned());
        let statuses: Statuses = [
            ("ported", "passed"),
            ("same end", "failed"),
            ("also", "passed"),
            ("filtered", "skipped"),
            ("later", "todo"),
            ("waiting", "pending"),
        ]
        .into_iter()
        .map(|(t, s)| (key(t), s.to_owned()))
        .collect();
        assert_eq!(
            (
                others_run(&statuses, &key("ported")),
                others_run(&statuses, &key("filtered"))
            ),
            (2, 3)
        );
    }

    #[test]
    fn reads_each_mutant_s_lines_from_the_listing() {
        let listing = json!([
            { "name": "m1", "file": "crates/a/src/lib.rs",
              "span": { "start": { "line": 3, "column": 1 }, "end": { "line": 5, "column": 2 } } },
            { "name": "m2", "file": "crates/a/src/lib.rs" },
        ]);
        assert_eq!(
            mutant_spans(&listing),
            BTreeMap::from([("m1".to_owned(), ("crates/a/src/lib.rs".to_owned(), 3, 5))])
        );
    }
}
