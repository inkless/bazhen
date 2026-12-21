//! The holder's mutant sweep, `scripts/xtask.sh holder-mutants`: every mutant cargo-mutants lists
//! in the holder crate, one group of its code at a time, run through falsify's runner. Each mutant
//! is judged by the holder's own tests, and one they miss by the stand-in daemon's chaos tests too
//! (docs/standards/testing.md § Falsification). It is a tool, not a check: its lines are for
//! someone to read, class each survivor and write the test that kills it.
//!
//! A mutant of the holder can signal any pid the mutated code computes, so a sweep runs only in a
//! sandbox. It mutates the tree in place, the uncommitted files too, and puts each file back as it
//! was. `--check` only lists the mutants and checks the classified equivalents, so it runs anywhere.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bazhen_rails::{Env, gate_env::gate_env};
use regex_automata::meta::Regex;

use crate::build_scope::Scope;
use crate::mutants::Mutant;
use crate::nextest::{RustTest, TestEvent, libtest_targets, test_events};
use crate::runner::{Ran, Runner};
use crate::rust_half::{
    Limits, UNMUTATED_RUN_SCALE, Unjudged, cargo_config_refused, counted, isolated, mutant_run_ms,
    run_timeout_ms, say, stop_on_signals,
};
use crate::text::{BadPattern, pattern, printable};

/// The crate the sweep mutates.
pub const CRATE: &str = "bazhen-holder";
/// The tests that judge every mutant: the holder's own.
const OWN_TESTS: &str = "package(bazhen-holder)";
/// The tests that judge a mutant the holder's own miss: the stand-in daemon's chaos tests.
const SUITE_TESTS: &str = "package(bazhen-stand-in-daemon)";
const SUITE_PACKAGE: &str = "bazhen-stand-in-daemon";
const SCRATCH_PREFIX: &str = "bz-holder-mutants-";

const SIGNAL_FILES: [&str; 5] = ["guard.rs", "child.rs", "session.rs", "pty.rs", "signals.rs"];
const LIFECYCLE_FILES: [&str; 1] = ["socket.rs"];
/// Every module lib.rs declares under `#[cfg(target_os = "macos")]`.
pub const MACOS_FILES: [&str; 1] = ["macos.rs"];
/// Functions of the server and its connections that close, drop, evict, accept, or look for the
/// socket again: what decides whether a peer's end, a stuck peer or a lost socket ends a terminal.
const LIFECYCLE_NAME: &str = r"^crates/bazhen-holder/src/(?:server|conn)\.rs:[0-9]+:[0-9]+: .*(?-u:\b)(?:Server::(?:accept|close_done|deadline|evict_stuck_snapshots|listening|release_writer|run|send_exit|turn|victim)|Connection::(?:deadline|drop_now|flush|hang_up|is_finished|is_gone|polled)|evicting_at)(?-u:\b)";

static LIFECYCLE: LazyLock<Result<Regex, BadPattern>> = LazyLock::new(|| pattern(LIFECYCLE_NAME));

/// The holder's code, by how much a gap in its tests costs, most first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// Code that sends signals, or decides what they reach.
    Signal,
    /// Binding and rebinding the socket, and the close and drop paths of the server.
    Lifecycle,
    Rest,
    /// The files compiled only on macOS. Elsewhere each of their mutants builds, passes every test
    /// and would read as missed. Groups go by file, so a macOS-only item in a file Linux shares
    /// stays in that file's group and reads as missed on Linux: classed by reading, not by a run.
    Macos,
}

impl Group {
    pub const ALL: [Self; 4] = [Self::Signal, Self::Lifecycle, Self::Rest, Self::Macos];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Signal => "signal",
            Self::Lifecycle => "lifecycle",
            Self::Rest => "rest",
            Self::Macos => "macos",
        }
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.name() == name)
    }

    /// The only OS its code compiles on, as `std::env::consts::OS` names it, where it isn't every one.
    #[must_use]
    pub fn compiled_only_on(self) -> Option<&'static str> {
        (self == Self::Macos).then_some("macos")
    }
}

impl fmt::Display for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Which group a mutant, by its cargo-mutants name, belongs to.
///
/// # Errors
///
/// The lifecycle pattern didn't build.
pub fn group_of(name: &str) -> Result<Group, BadPattern> {
    let file = name
        .strip_prefix("crates/")
        .and_then(|rest| rest.split_once("/src/"))
        .and_then(|(_, rest)| rest.split_once(':'))
        .map_or("", |(file, _)| file);
    if SIGNAL_FILES.contains(&file) {
        return Ok(Group::Signal);
    }
    if LIFECYCLE_FILES.contains(&file) {
        return Ok(Group::Lifecycle);
    }
    if MACOS_FILES.contains(&file) {
        return Ok(Group::Macos);
    }
    let lifecycle = LIFECYCLE.as_ref().map_err(Clone::clone)?;
    Ok(if lifecycle.is_match(name) {
        Group::Lifecycle
    } else {
        Group::Rest
    })
}

/// A survivor class a sweep read and found to change nothing, left out of every group so a
/// re-sweep doesn't triage it again. It names its mutants by their function and mutation, not
/// their line, so an edit to the code around one doesn't move the exclusion onto another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Equivalent {
    /// A regex on a mutant's name. falsify's regex has no Unicode classes, so it says `[0-9]`, not
    /// `\d`, and `(?-u:\b)`, not `\b`.
    pub re: &'static str,
    /// Text the mutant's line of source holds: of the mutants `re` names, only those it takes.
    /// It tells apart two mutants a name can't, such as those of two functions of one name.
    pub on: Option<&'static str>,
    /// How many mutants it takes today: a different count means the code moved under it.
    pub count: usize,
    /// Why none of them changes what the code does.
    pub why: &'static str,
}

/// The classified equivalents. Anything that isn't one of these is a gap or a catch, not here.
pub const EQUIVALENTS: [Equivalent; 12] = [
    Equivalent {
        re: r"^crates/bazhen-holder/src/conn\.rs:[0-9]+:30: replace \+ with \* in Connection::requeue_exited$",
        on: Some(".map_or(0, |i| i + 1)"),
        count: 1,
        why: "`i * 1` starts the search at the `respawned` frame, which is never `exit`, so the same frame is found",
    },
    Equivalent {
        re: r"^crates/bazhen-holder/src/holder\.rs:[0-9]+:[0-9]+: replace Output::take_replies -> Vec<u8> with vec!\[[01]?\]$",
        on: None,
        count: 3,
        why: "`vec![]` is `Vec::new()`; the default reaches only `Discard` and tests, and `Screen`, the only production output, overrides it",
    },
    Equivalent {
        re: r"^crates/bazhen-holder/src/holder\.rs:[0-9]+:[0-9]+: replace \| with \^ in Holder<O>::master_interest$",
        on: None,
        count: 1,
        why: "`IN` and `OUT` are disjoint bits, so `^` is `|`",
    },
    Equivalent {
        re: r"^crates/bazhen-holder/src/holder\.rs:[0-9]+:[0-9]+: replace \|\| with && in Holder<O>::flush_input$",
        on: None,
        count: 1,
        why: "`&&` returns only on an empty queue with the master closed; an empty queue writes nothing, and input is never queued once the master closes",
    },
    Equivalent {
        re: r"^crates/bazhen-holder/src/holder\.rs:[0-9]+:[0-9]+: replace < with <= in Holder<O>::read_master$",
        on: None,
        count: 1,
        why: "one more read in a turn, only when the turn's reads came to exactly the cap, which still holds to within a chunk",
    },
    Equivalent {
        re: r"^crates/bazhen-holder/src/input\.rs:[0-9]+:[0-9]+: replace < with <= in InputQueue::write_to$",
        on: None,
        count: 1,
        why: "at the cap the extra pass takes a chunk of `min(len, 0)` bytes, which is empty, and breaks",
    },
    Equivalent {
        re: r"^crates/bazhen-holder/src/log\.rs:[0-9]+:[0-9]+: replace <impl Write for Line<'_, W>>::flush -> io::Result<\(\)> with Ok\(\(\)\)$",
        on: None,
        count: 1,
        why: "a `Line` holds a `BoundedLog`, whose `flush` is `Ok(())`: it writes each line whole as it comes",
    },
    Equivalent {
        re: r"^crates/bazhen-holder/src/server\.rs:[0-9]+:17: replace != with == in foreground$",
        on: Some("if pgid != child &&"),
        count: 1,
        why: "`pgid != child` gives the same answer with a job in front; the mutant re-reads the child's own start, which can't differ while it is unreaped, and skips the re-read of another group, which differs only in a pid-reuse race",
    },
    Equivalent {
        re: r"^crates/bazhen-holder/src/start_time\.rs:[0-9]+:68: replace == with != in read$",
        on: Some("e.raw_os_error() == Some(libc::ESRCH)"),
        count: 1,
        why: "a gone process fails the open with `ENOENT`, already `Absent`; `ESRCH` comes only from an exit between the open and the read, and untestable without injecting the read",
    },
    Equivalent {
        re: r"^crates/bazhen-holder/src/start_time\.rs:[0-9]+:5: replace read -> Result<u64, StartTimeError> with Ok\([01]\)$",
        on: Some("crate::macos::start_seconds(pid)"),
        count: 2,
        why: "the macOS `read`, which Linux doesn't compile, so here the mutant changes nothing; `says_what_ps_says_…` kills it on `rust (macos)`",
    },
    Equivalent {
        re: r"^crates/bazhen-holder/src/macos\.rs:[0-9]+:[0-9]+: replace (?:\+ with [-*]|/ with [%*]) in pids$",
        on: None,
        count: 4,
        why: "each changes only the slack over the sized length: less is `ENOMEM` on a race, which retries; more goes unused",
    },
    Equivalent {
        re: r"^crates/bazhen-holder/src/macos\.rs:[0-9]+:[0-9]+: replace == with != in pids$",
        on: None,
        count: 1,
        why: "the `ENOMEM` retry differs only when processes start between the two calls, or on another error; untestable without injecting the syscall",
    },
];

/// The mutants of `names` that `equivalents` take, and each way an equivalent no longer takes what
/// it was classed for: another count, or a name with no file and line where it reads the line.
///
/// # Errors
///
/// An equivalent's pattern didn't build.
pub fn equivalents_taken(
    names: &[String],
    equivalents: &[Equivalent],
    line_of: &dyn Fn(&str, usize) -> Option<String>,
) -> Result<(BTreeSet<String>, Vec<String>), BadPattern> {
    let mut taken = BTreeSet::new();
    let mut faults = Vec::new();
    for e in equivalents {
        let re = pattern(e.re)?;
        let mut found = 0;
        for name in names.iter().filter(|n| re.is_match(n.as_str())) {
            if let Some(on) = e.on {
                let mut place = name.splitn(3, ':');
                let (Some(file), Some(line)) = (place.next(), place.next()) else {
                    faults.push(format!("{name} has no file and line"));
                    continue;
                };
                let Ok(line) = line.parse::<usize>() else {
                    faults.push(format!("{name} has no file and line"));
                    continue;
                };
                if !line_of(file, line).is_some_and(|text| text.contains(on)) {
                    continue;
                }
            }
            found += 1;
            taken.insert(name.clone());
        }
        if found != e.count {
            let on =
                e.on.map_or_else(String::new, |on| format!(" on a line with {on}"));
            faults.push(format!(
                "the equivalent {}{on} takes {found} mutants, not the {} it was classed for",
                e.re, e.count
            ));
        }
    }
    Ok((taken, faults))
}

/// Which of a selection a run takes: the `index`th of every `of`, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shard {
    pub index: usize,
    pub of: usize,
}

impl Shard {
    fn takes(self, at: usize) -> bool {
        at % self.of == self.index
    }
}

/// What a run does.
#[derive(Debug)]
pub enum Args {
    /// Lists the mutants and checks the equivalents, building nothing.
    Check,
    Sweep {
        group: Group,
        shard: Option<Shard>,
        /// Of the group's mutants, only those whose name this matches.
        only: Option<Regex>,
    },
}

/// The usage every refusal of the command line ends with.
#[must_use]
pub fn usage() -> String {
    let groups: Vec<&str> = Group::ALL.into_iter().map(Group::name).collect();
    format!(
        "usage: holder-mutants --group <{}> [--shard k/n] [--only <regex>] | --check",
        groups.join("|")
    )
}

/// The run `args` asks for.
///
/// # Errors
///
/// Arguments it doesn't take, with why.
pub fn parse_args(args: &[OsString]) -> Result<Args, String> {
    let words: Vec<String> = args
        .iter()
        .map(|a| a.to_str().map(str::to_owned))
        .collect::<Option<_>>()
        .ok_or_else(|| format!("an argument that isn't text\n{}", usage()))?;
    if words == ["--check"] {
        return Ok(Args::Check);
    }
    let (mut group, mut shard, mut only) = (None, None, None);
    let mut rest = words.iter();
    while let Some(flag) = rest.next() {
        let value = rest
            .next()
            .ok_or_else(|| format!("{flag} takes a value\n{}", usage()))?;
        match flag.as_str() {
            "--group" => {
                group = Some(
                    Group::named(value).ok_or_else(|| format!("no group {value}\n{}", usage()))?,
                );
            }
            "--shard" => shard = Some(parse_shard(value)?),
            "--only" if !value.is_empty() => {
                only = Some(pattern(value).map_err(|e| format!("--only {value}: {}", e.0))?);
            }
            "--only" => return Err("--only takes a regex of mutant names".to_owned()),
            _ => return Err(format!("no argument {flag}\n{}", usage())),
        }
    }
    let group = group.ok_or_else(usage)?;
    Ok(Args::Sweep { group, shard, only })
}

fn parse_shard(value: &str) -> Result<Shard, String> {
    let whole = |t: &str| {
        (!t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
            .then(|| t.parse::<usize>().ok())
            .flatten()
    };
    value
        .split_once('/')
        .and_then(|(k, n)| {
            Some(Shard {
                index: whole(k)?,
                of: whole(n)?,
            })
        })
        .filter(|s| s.index < s.of)
        .ok_or_else(|| format!("--shard takes k/n, from 0/n to (n-1)/n, not {value}"))
}

/// The mutants a run judges, in the order it judges them: `group`'s in `listed`, which is each
/// file's in turn, less those `taken` as equivalent, then those `only` names, then `shard`'s.
///
/// # Errors
///
/// The lifecycle pattern didn't build.
pub fn selected(
    listed: Vec<Mutant>,
    group: Group,
    taken: &BTreeSet<String>,
    only: Option<&Regex>,
    shard: Option<Shard>,
) -> Result<Vec<Mutant>, BadPattern> {
    let mut chosen = Vec::new();
    for mutant in listed {
        if group_of(&mutant.name)? == group
            && !taken.contains(&mutant.name)
            && only.is_none_or(|re| re.is_match(&mutant.name))
        {
            chosen.push(mutant);
        }
    }
    Ok(chosen
        .into_iter()
        .enumerate()
        .filter(|(at, _)| shard.is_none_or(|s| s.takes(*at)))
        .map(|(_, m)| m)
        .collect())
}

/// What a mutant came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    /// A test of the holder failed.
    Caught,
    /// The holder's tests passed, and a chaos test failed.
    Suite,
    /// Every test passed: a gap in the tests, or a mutant that changes nothing.
    Missed,
    /// No test was ended by a failure, and one, or the run, was ended at its limit.
    Timeout,
    /// It didn't build, or no test ran under it.
    Unviable,
    /// A run ended without a result for each of its tests: a test killed at its memory cap, or
    /// nextest itself ended as it doesn't for a test's failure. Neither a gap nor a catch.
    Aborted,
    /// Its patch left its file as it was, so nothing ran.
    Unapplied,
}

impl Verdict {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Caught => "caught",
            Self::Suite => "suite",
            Self::Missed => "missed",
            Self::Timeout => "timeout",
            Self::Unviable => "unviable",
            Self::Aborted => "aborted",
            Self::Unapplied => "unapplied",
        }
    }
}

/// What one run of tests under a mutant came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// These tests failed, each with where it panicked and why, where it says.
    Failed(Vec<String>),
    /// Every test passed: how many ran.
    Passed(usize),
    TimedOut,
    Unviable,
    /// The run ended without a result for each test, and why.
    Aborted(String),
}

/// What a run came to from its libtest events and how it ended. A test killed at its memory cap
/// aborts the run, since no test failed on an assertion. Otherwise a failure that isn't a time limit
/// catches the mutant whatever else happened, since a test failed on it. A run with no failure that
/// nextest ended other than with a pass, its tests' failure or its build's is aborted: tests it
/// didn't finish would read as passing. A mutant that doesn't build runs no test, which is what
/// reads as unviable.
#[must_use]
pub(crate) fn stage_of(ran: &Ran, events: &[TestEvent]) -> Stage {
    if ran.memory_killed {
        return Stage::Aborted("a test was killed at its memory cap".to_owned());
    }
    let failed: Vec<&TestEvent> = events
        .iter()
        .filter(|e| e.event == "failed" && !e.timed_out())
        .collect();
    if !failed.is_empty() {
        return Stage::Failed(failures(&failed));
    }
    if ran.timed_out || events.iter().any(TestEvent::timed_out) {
        return Stage::TimedOut;
    }
    let passed = events.iter().filter(|e| e.event == "ok").count();
    match (ran.exit, passed) {
        (Some(NEXTEST_PASSED | NEXTEST_BUILD_FAILED), 0) => Stage::Unviable,
        (Some(NEXTEST_PASSED), passed) => Stage::Passed(passed),
        (Some(code), _) => Stage::Aborted(format!("nextest exited {code} with no test failed")),
        (None, _) => Stage::Aborted("a signal ended nextest".to_owned()),
    }
}

/// nextest's exit codes: every test passed, and the build failed.
const NEXTEST_PASSED: i32 = 0;
const NEXTEST_BUILD_FAILED: i32 = 101;

/// Each failed test once, then where each panicked and why.
fn failures(failed: &[&TestEvent]) -> Vec<String> {
    let mut named: Vec<String> = Vec::new();
    for e in failed {
        if !named.contains(&e.test) {
            named.push(e.test.clone());
        }
    }
    let panics = failed.iter().flat_map(|e| {
        let stdout = printable(&e.stdout);
        let lines: Vec<&str> = stdout.lines().map(str::trim).collect();
        lines
            .iter()
            .enumerate()
            .filter_map(|(i, line)| {
                let place = line.split_once("panicked at ")?.1.strip_suffix(':')?;
                Some(format!(
                    "{place}: {}",
                    lines.get(i + 1).copied().unwrap_or("")
                ))
            })
            .collect::<Vec<_>>()
    });
    named.into_iter().chain(panics).collect()
}

/// A mutant's verdict from the holder's own tests' run, and the chaos tests' where they ran.
#[must_use]
pub fn verdict(own: &Stage, suite: Option<&Stage>) -> Verdict {
    match (own, suite) {
        (Stage::Failed(_), _) => Verdict::Caught,
        (Stage::TimedOut, _) | (Stage::Passed(_), Some(Stage::TimedOut)) => Verdict::Timeout,
        (Stage::Unviable, _) | (Stage::Passed(_), Some(Stage::Unviable)) => Verdict::Unviable,
        (Stage::Aborted(_), _) | (Stage::Passed(_), Some(Stage::Aborted(_))) => Verdict::Aborted,
        (Stage::Passed(_), Some(Stage::Failed(_))) => Verdict::Suite,
        (Stage::Passed(_), _) => Verdict::Missed,
    }
}

/// The line a mutant's verdict prints, then, for a mutant caught in a run narrowed by `--only`,
/// what failed on it, each line indented.
#[must_use]
pub fn mutant_lines(
    name: &str,
    verdict: Verdict,
    own: Option<&Stage>,
    notes: &[String],
    narrowed: bool,
) -> Vec<String> {
    let ran = match own {
        Some(Stage::Passed(n)) => format!("\t{}", counted(*n, "holder test")),
        _ => String::new(),
    };
    let notes: String = notes.iter().fold(String::new(), |mut all, n| {
        all.push_str(" (");
        all.push_str(n);
        all.push(')');
        all
    });
    let mut lines = vec![format!("{}\t{name}{ran}{notes}", verdict.name())];
    if let (true, Some(Stage::Failed(why))) = (narrowed, own) {
        if why.is_empty() {
            lines.push("\t(no failing test found)".to_owned());
        }
        lines.extend(why.iter().map(|line| format!("\t{line}")));
    }
    lines
}

/// The counts line a run ends with.
#[must_use]
pub fn counts_line(group: Group, verdicts: &[Verdict]) -> String {
    let mut counts: BTreeMap<Verdict, usize> = BTreeMap::new();
    for v in verdicts {
        *counts.entry(*v).or_default() += 1;
    }
    let said: Vec<String> = counts
        .iter()
        .map(|(v, n)| format!("{} {n}", v.name()))
        .collect();
    format!(
        "holder-mutants: {group}: {}: {}",
        counted(verdicts.len(), "mutant"),
        if said.is_empty() {
            "none".to_owned()
        } else {
            said.join(", ")
        }
    )
}

/// A folder of the run's own for what its commands say, removed however the run ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(env: &Env) -> Result<Self, Unjudged> {
        let tmp = env
            .get(&OsString::from("TMPDIR"))
            .filter(|t| !t.is_empty())
            .map_or_else(std::env::temp_dir, PathBuf::from);
        let dir = tmp.join(format!(
            "{SCRATCH_PREFIX}{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos())
        ));
        fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A folder left behind is only space in the temporary folder.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn refused(why: impl Into<String>) -> Unjudged {
    Unjudged::Refused(format!("holder-mutants: {}", why.into()))
}

/// The tree a sweep mutates in place, and what it reads there.
#[derive(Debug, Clone, Copy)]
pub struct Tree<'a> {
    pub root: &'a Path,
    /// The tree the sweep was built from, whose `scripts/xtask.sh` runs capped.
    pub rail_root: &'a Path,
    pub env: &'a Env,
    /// The survivors classed as equivalent: [`EQUIVALENTS`], but in a test.
    pub equivalents: &'a [Equivalent],
}

/// A runner over `tree`, building into a target folder of its own.
fn runner(tree: Tree<'_>, scratch: &Path) -> Result<Runner, Unjudged> {
    let mut cargo_env = gate_env(isolated(tree.env));
    cargo_env.insert(
        "CARGO_TARGET_DIR".into(),
        tree.root.join("target/holder-mutants").into_os_string(),
    );
    let timeout_ms = run_timeout_ms(tree.env)?;
    Ok(Runner {
        dir: tree.root.to_path_buf(),
        scratch: scratch.to_path_buf(),
        rail_root: tree.rail_root.to_path_buf(),
        env: tree.env.clone(),
        cargo_env,
        timeout_ms,
        timeout_set: false,
    })
}

/// The crate's mutants, each file's in turn, the equivalents they take, and whether any equivalent
/// no longer takes what it was classed for.
fn listing(runner: &Runner, tree: Tree<'_>) -> Result<(Vec<Mutant>, BTreeSet<String>), Unjudged> {
    let selection = ["--diff", "--package", CRATE].map(OsStr::new);
    let listed = runner.list_mutants(&selection).map_err(|why| {
        refused(format!(
            "`cargo-mutants mutants --list` failed ({why}); run it in the repository to see why"
        ))
    })?;
    let names: Vec<String> = listed.iter().map(|m| m.name.clone()).collect();
    let mut sources: BTreeMap<String, Option<Vec<String>>> = BTreeMap::new();
    for file in listed.iter().map(|m| m.file.clone()) {
        sources.entry(file).or_insert_with_key(|file| {
            fs::read_to_string(tree.root.join(file))
                .ok()
                .map(|text| text.lines().map(str::to_owned).collect())
        });
    }
    let line_of = |file: &str, line: usize| -> Option<String> {
        sources
            .get(file)?
            .as_ref()?
            .get(line.checked_sub(1)?)
            .cloned()
    };
    let (taken, faults) = equivalents_taken(&names, tree.equivalents, &line_of)?;
    if !faults.is_empty() {
        return Err(refused(format!(
            "the classified equivalents no longer take what was classed:\n{}",
            faults.join("\n")
        )));
    }
    Ok((listed, taken))
}

/// Lists the crate's mutants and checks the equivalents, building nothing: what CI runs on a push.
///
/// # Errors
///
/// A listing that failed, or an equivalent that no longer takes what it was classed for.
pub fn check(tree: Tree<'_>) -> Result<(), Unjudged> {
    let scratch = Scratch::new(tree.env)?;
    let runner = runner(tree, &scratch.0)?;
    let (listed, taken) = listing(&runner, tree)?;
    let mut by_group: BTreeMap<Group, usize> = BTreeMap::new();
    for m in listed.iter().filter(|m| !taken.contains(&m.name)) {
        *by_group.entry(group_of(&m.name)?).or_default() += 1;
    }
    let groups: Vec<String> = by_group.iter().map(|(g, n)| format!("{g} {n}")).collect();
    say(&format!(
        "holder-mutants: {} listed, {} of them equivalent, which hold: {}",
        counted(listed.len(), "mutant"),
        taken.len(),
        groups.join(", ")
    ));
    Ok(())
}

/// Sweeps `group`'s mutants in `tree`, printing a line for each as it is judged on
/// stdout, then the counts. It refuses before it builds anything when the equivalents no longer
/// take what was classed, or the holder's tests don't pass, or leave processes running, unmutated.
///
/// # Errors
///
/// What kept the mutants from being listed or judged, said as the sweep says it.
pub fn sweep(
    tree: Tree<'_>,
    group: Group,
    shard: Option<Shard>,
    only: Option<&Regex>,
    print: &mut dyn FnMut(&str),
) -> Result<(), Unjudged> {
    if let Some(os) = group.compiled_only_on()
        && os != std::env::consts::OS
    {
        return Err(refused(format!(
            "the {group} group's code is compiled only on {os}, so here every mutant of it would \
             read as missed"
        )));
    }
    stop_on_signals()?;
    if let Some(refusal) = cargo_config_refused(tree.root, tree.env, "sweeps the holder's mutants")
    {
        return Err(refusal);
    }
    let scratch = Scratch::new(tree.env)?;
    let runner = runner(tree, &scratch.0)?;
    let (listed, taken) = listing(&runner, tree)?;
    let mutants = selected(listed, group, &taken, only, shard)?;
    if mutants.is_empty() && only.is_some() {
        return Err(refused(format!("--only names no mutant of {group}")));
    }
    let owners = BTreeSet::from([CRATE.to_owned(), SUITE_PACKAGE.to_owned()]);
    let scope = match runner.scope(&owners)? {
        Ok(scope) => scope,
        Err(why) => {
            say(&format!(
                "holder-mutants: the runs build the whole workspace, as the crates the holder's \
                 tests need can't be told: {why}"
            ));
            Scope::Workspace
        }
    };
    let report = runner.list_tests(&scope)?.ok_or_else(|| {
        refused("`cargo-nextest nextest list` failed; run `make test-holder` to see why")
    })?;
    let targets = libtest_targets(&report).map_err(|e| refused(e.to_string()))?;
    let judge = Judge {
        runner: &runner,
        scope,
        targets,
        fail_fast: only.is_none(),
    };
    let limits = judge.unmutated()?;
    let mut verdicts = Vec::new();
    let start = Instant::now();
    for mutant in &mutants {
        let (judged, own, notes) = judge.mutant(mutant, &limits)?;
        verdicts.push(judged);
        for line in mutant_lines(&mutant.name, judged, own.as_ref(), &notes, only.is_some()) {
            print(&line);
        }
    }
    let each = start
        .elapsed()
        .checked_div(u32::try_from(mutants.len()).unwrap_or(u32::MAX).max(1))
        .unwrap_or_default();
    print(&format!(
        "holder-mutants: {group}: {:.1} s of build and tests each",
        each.as_secs_f64()
    ));
    print(&counts_line(group, &verdicts));
    Ok(())
}

/// How many tests passed in the unmutated run, which `stage` is and `ran` what capped said of: or
/// why the sweep refuses, since a failure would read every mutant as caught, and a leak is a test's
/// own.
fn unmutated_passed(stage: Stage, ran: &Ran) -> Result<usize, Unjudged> {
    let passed = match stage {
        Stage::Passed(passed) => passed,
        Stage::Failed(why) => {
            return Err(refused(format!(
                "the holder's tests fail unmutated, so every mutant would read as caught:\n{}",
                why.join("\n")
            )));
        }
        Stage::TimedOut => {
            return Err(refused("the holder's tests ran past their limit unmutated"));
        }
        Stage::Unviable => {
            return Err(refused(
                "the holder's tests didn't build or run unmutated; run `make test-holder` to see \
                 why",
            ));
        }
        Stage::Aborted(why) => {
            // What the run said (capped's and nextest's stderr, kept in a log of the step's) is
            // the only account of why it ended, as no test failed.
            return Err(refused(format!(
                "the holder's tests didn't finish unmutated ({why}), so passing under a mutant \
                 would mean nothing; the run said:\n{}",
                crate::rust_half::indented_tail(&crate::rust_half::without_capped_report(&ran.err))
            )));
        }
    };
    match &ran.left {
        Some(left) => Err(refused(format!(
            "the holder's tests left {left} running unmutated: a test's own leak"
        ))),
        None => Ok(passed),
    }
}

/// What capped said of a run under a mutant, for the mutant's line: what it left running, and
/// whether a test of it was killed at its memory cap.
fn notes_of(ran: &Ran) -> Vec<String> {
    let mut notes = Vec::new();
    if let Some(left) = &ran.left {
        notes.push(format!("left {left} running"));
    }
    if ran.memory_killed {
        notes.push("memory-killed".to_owned());
    }
    notes
}

/// Runs the holder's tests in one scope, and reads their results.
struct Judge<'a> {
    runner: &'a Runner,
    scope: Scope,
    targets: BTreeMap<String, String>,
    /// Whether a run under a mutant ends at its first failing test: one is all a verdict needs,
    /// but a run narrowed by `--only` shows every test that failed.
    fail_fast: bool,
}

impl Judge<'_> {
    fn stage(
        &self,
        filter: &str,
        limits: &Limits,
    ) -> Result<(Stage, Ran, Vec<TestEvent>), Unjudged> {
        let ran = self.runner.run_tests(&self.scope, filter, limits)?;
        let events = test_events(&ran.out, &self.targets);
        let stage = stage_of(&ran, &events);
        Ok((stage, ran, events))
    }

    /// Runs every test unmutated, and each one's limit under a mutant from how long it took. A run
    /// in which any fails, runs out of time, or leaves processes running refuses the sweep.
    fn unmutated(&self) -> Result<Limits, Unjudged> {
        let limits = Limits::unmutated(self.runner.timeout_ms.saturating_mul(UNMUTATED_RUN_SCALE));
        let start = Instant::now();
        let (stage, ran, events) = self.stage(&format!("{OWN_TESTS} | {SUITE_TESTS}"), &limits)?;
        let took = start.elapsed();
        let passed = unmutated_passed(stage, &ran)?;
        say(&format!(
            "holder-mutants: {} passed unmutated in {} s",
            counted(passed, "test"),
            took.as_secs()
        ));
        let each: Vec<(RustTest, Option<Duration>)> = events
            .iter()
            .filter(|e| e.event == "ok")
            .filter_map(|e| {
                let (target, path) = e.test.split_once(' ')?;
                let test = RustTest {
                    target: target.to_owned(),
                    path: path.to_owned(),
                };
                Some((test, e.exec_time))
            })
            .collect();
        Ok(Limits::under_mutants(
            mutant_run_ms(self.runner.timeout_ms, took),
            &each,
            self.fail_fast,
        ))
    }

    /// `mutant`'s verdict, the holder's own tests' run of it where it was applied, and what capped
    /// said of its runs.
    fn mutant(
        &self,
        mutant: &Mutant,
        limits: &Limits,
    ) -> Result<(Verdict, Option<Stage>, Vec<String>), Unjudged> {
        let mut own = None;
        let mut suite = None;
        let mut notes = Vec::new();
        let mut note_of = |ran: &Ran| notes.extend(notes_of(ran));
        let applied = self.runner.with_mutant(mutant, || {
            let (stage, ran, _) = self.stage(OWN_TESTS, limits)?;
            note_of(&ran);
            if matches!(stage, Stage::Passed(_)) {
                let (chaos, ran, _) = self.stage(SUITE_TESTS, limits)?;
                note_of(&ran);
                suite = Some(chaos);
            }
            own = Some(stage);
            Ok(())
        })?;
        let judged = match (&own, applied) {
            (Some(own), true) => verdict(own, suite.as_ref()),
            _ => Verdict::Unapplied,
        };
        Ok((judged, own, notes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "crates/bazhen-holder/src";

    fn name(file: &str, what: &str) -> String {
        format!("{SRC}/{file}:10:5: {what}")
    }

    fn event(test: &str, event: &str, stdout: &str, reason: Option<&str>) -> TestEvent {
        TestEvent {
            test: test.to_owned(),
            event: event.to_owned(),
            stdout: stdout.to_owned(),
            reason: reason.map(str::to_owned),
            exec_time: None,
        }
    }

    #[test]
    fn says_where_a_test_panicked_and_why_with_what_it_printed_made_printable() {
        let failed = event(
            "conn::t",
            "failed",
            "thread 'conn::t' panicked at src/conn.rs:3:9:\n\u{1b}[31m::error::forged\u{1b}[0m\
             \r::warning::x ##[error]y\u{202e}z\n",
            None,
        );
        let said = failures(&[&failed]);
        // Past the panic's place: a failure that printed a place outside test code would read to
        // falsify as a panic raised there.
        let why: Vec<&str> = said
            .iter()
            .map(|line| line.strip_prefix("src/conn.rs:3:9: ").unwrap_or(line))
            .collect();
        assert_eq!(
            why,
            ["conn::t", "\\::error::forged ::warning::x #\\#[error]y z"]
        );
    }

    #[test]
    fn groups_a_mutant_by_its_file_and_a_server_s_lifecycle_function_by_name() {
        let groups = [
            name("child.rs", "replace ends -> bool with true"),
            name("socket.rs", "replace bind with ()"),
            name("server.rs", "replace Server::accept -> bool with false"),
            name("conn.rs", "replace Connection::hang_up with ()"),
            name(
                "server.rs",
                "replace Server::accepted_count -> usize with 0",
            ),
            name("server.rs", "replace Server::write with ()"),
            name("engine.rs", "replace Server::accept with ()"),
            name("macos.rs", "replace pids -> Vec<i32> with vec![]"),
        ]
        .map(|n| group_of(&n));
        assert_eq!(
            groups,
            [
                Ok(Group::Signal),
                Ok(Group::Lifecycle),
                Ok(Group::Lifecycle),
                Ok(Group::Lifecycle),
                Ok(Group::Rest),
                Ok(Group::Rest),
                Ok(Group::Rest),
                Ok(Group::Macos),
            ]
        );
    }

    #[test]
    fn takes_an_equivalent_s_mutants_by_name_and_line_and_faults_one_whose_count_moved()
    -> Result<(), BadPattern> {
        let read = |line: usize| {
            format!(
                "{SRC}/start_time.rs:{line}:5: replace read -> Result<u64, StartTimeError> with Ok(0)"
            )
        };
        let names = vec![
            read(59),
            read(76),
            name("ring.rs", "replace len -> usize with 0"),
        ];
        let equivalent = Equivalent {
            re: r"^crates/bazhen-holder/src/start_time\.rs:[0-9]+:5: replace read -> Result<u64, StartTimeError> with Ok\(0\)$",
            on: Some("macos::start_seconds"),
            count: 1,
            why: "",
        };
        let source = |at: usize| {
            move |file: &str, line: usize| {
                (file.ends_with("start_time.rs") && line == at)
                    .then(|| "    crate::macos::start_seconds(pid)".to_owned())
            }
        };
        let (taken, faults) = equivalents_taken(&names, &[equivalent], &source(76))?;
        assert_eq!((taken, faults), (BTreeSet::from([read(76)]), Vec::new()));
        let (taken, faults) = equivalents_taken(&names, &[equivalent], &source(80))?;
        assert_eq!(taken, BTreeSet::new());
        assert_eq!(faults.len(), 1);
        assert!(faults[0].ends_with("takes 0 mutants, not the 1 it was classed for"));
        Ok(())
    }

    #[test]
    fn every_classified_equivalent_builds_and_names_only_the_holder_s_mutants() {
        assert!(EQUIVALENTS.iter().all(|e| pattern(e.re).is_ok()
            && e.re.starts_with(r"^crates/bazhen-holder/src/")
            && e.count > 0
            && !e.why.is_empty()));
    }

    #[test]
    fn selects_the_group_less_equivalents_then_only_s_names_then_each_shard_s_share()
    -> Result<(), BadPattern> {
        let mutant = |file: &str, what: &str| Mutant {
            name: name(file, what),
            file: format!("{SRC}/{file}"),
            patch: String::new(),
        };
        let listed = vec![
            mutant("child.rs", "a"),
            mutant("guard.rs", "b"),
            mutant("ring.rs", "c"),
            mutant("child.rs", "d"),
            mutant("guard.rs", "e"),
            mutant("pty.rs", "f"),
        ];
        let taken = BTreeSet::from([name("guard.rs", "e")]);
        let names = |chosen: Vec<Mutant>| chosen.into_iter().map(|m| m.name).collect::<Vec<_>>();
        let all = names(selected(listed.clone(), Group::Signal, &taken, None, None)?);
        assert_eq!(
            all,
            ["a", "b", "d", "f"].map(|w| {
                let file = match w {
                    "a" | "d" => "child.rs",
                    "b" => "guard.rs",
                    _ => "pty.rs",
                };
                name(file, w)
            })
        );
        let shards: Vec<Vec<String>> = (0..3)
            .map(|index| {
                selected(
                    listed.clone(),
                    Group::Signal,
                    &taken,
                    None,
                    Some(Shard { index, of: 3 }),
                )
                .map(names)
            })
            .collect::<Result<_, _>>()?;
        let mut together: Vec<String> = shards.concat();
        together.sort();
        let mut sorted = all.clone();
        sorted.sort();
        assert_eq!(together, sorted);
        assert!(shards.iter().all(|s| !s.is_empty()));
        let only = pattern(r": [ad]$")?;
        assert_eq!(
            names(selected(listed, Group::Signal, &taken, Some(&only), None)?),
            [name("child.rs", "a"), name("child.rs", "d")]
        );
        Ok(())
    }

    #[test]
    fn takes_a_group_shard_and_regex_or_check_and_refuses_anything_else() {
        let parse =
            |words: &[&str]| parse_args(&words.iter().map(OsString::from).collect::<Vec<_>>());
        assert!(matches!(parse(&["--check"]), Ok(Args::Check)));
        assert!(matches!(
            parse(&["--group", "lifecycle", "--shard", "2/4", "--only", "conn"]),
            Ok(Args::Sweep {
                group: Group::Lifecycle,
                shard: Some(Shard { index: 2, of: 4 }),
                only: Some(_),
            })
        ));
        for bad in [
            &[][..],
            &["--group", "all"],
            &["--group", "rest", "--shard", "4/4"],
            &["--group", "rest", "--shard", "1/0"],
            &["--group", "rest", "--shard", "x"],
            &["--group", "rest", "--only", ""],
            &["--group", "rest", "--only", "("],
            &["--group", "rest", "--jobs", "2"],
            &["--group"],
            &["--check", "--group", "rest"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn judges_a_mutant_by_the_holder_s_tests_then_a_survivor_by_the_chaos_tests() {
        let ok = event("a t", "ok", "", None);
        let failed = event(
            "a u",
            "failed",
            "thread 'u' panicked at crates/a/tests/u.rs:9:5:\nassertion failed: x\n",
            None,
        );
        let limit = event("a v", "failed", "", Some("time limit exceeded"));
        let ended = |exit| Ran {
            exit,
            ..Ran::default()
        };
        let own = |timed_out, events: &[TestEvent]| {
            let code = if events.iter().any(|e| e.event == "failed") {
                100
            } else {
                0
            };
            stage_of(
                &Ran {
                    timed_out,
                    ..ended(Some(code))
                },
                events,
            )
        };
        let passed = own(false, std::slice::from_ref(&ok));
        let caught = own(false, &[ok.clone(), failed.clone(), limit.clone()]);
        assert_eq!(
            [
                verdict(&caught, None),
                verdict(&own(false, &[ok.clone(), limit.clone()]), None),
                verdict(&own(true, std::slice::from_ref(&ok)), None),
                verdict(&own(false, &[]), None),
                verdict(&stage_of(&ended(Some(101)), &[]), None),
                verdict(&passed, Some(&own(false, std::slice::from_ref(&failed)))),
                verdict(&passed, Some(&own(false, &[limit]))),
                verdict(&passed, Some(&own(false, &[]))),
                verdict(&passed, Some(&own(false, std::slice::from_ref(&ok)))),
            ],
            [
                Verdict::Caught,
                Verdict::Timeout,
                Verdict::Timeout,
                Verdict::Unviable,
                Verdict::Unviable,
                Verdict::Suite,
                Verdict::Timeout,
                Verdict::Unviable,
                Verdict::Missed,
            ]
        );
        // A run that ended with no failure but not as nextest ends a pass is never a pass: tests
        // it didn't finish would read as passing. A memory kill aborts even a run with a failure.
        let killed = Ran {
            memory_killed: true,
            ..ended(Some(100))
        };
        let aborted = [
            stage_of(&ended(Some(137)), std::slice::from_ref(&ok)),
            stage_of(&ended(None), std::slice::from_ref(&ok)),
            stage_of(&ended(Some(100)), std::slice::from_ref(&ok)),
            stage_of(&ended(None), &[]),
            stage_of(&killed, &[ok.clone(), failed.clone()]),
        ];
        assert_eq!(
            aborted,
            [
                Stage::Aborted("nextest exited 137 with no test failed".to_owned()),
                Stage::Aborted("a signal ended nextest".to_owned()),
                Stage::Aborted("nextest exited 100 with no test failed".to_owned()),
                Stage::Aborted("a signal ended nextest".to_owned()),
                Stage::Aborted("a test was killed at its memory cap".to_owned()),
            ]
        );
        assert_eq!(
            [
                verdict(&aborted[0], None),
                verdict(&passed, Some(&aborted[1])),
            ],
            [Verdict::Aborted, Verdict::Aborted]
        );
        assert_eq!(
            caught,
            Stage::Failed(vec![
                "a u".to_owned(),
                "crates/a/tests/u.rs:9:5: assertion failed: x".to_owned()
            ])
        );
    }

    #[test]
    fn refuses_an_unmutated_run_that_fails_or_leaks_and_notes_what_a_mutant_s_run_left() {
        let ran = |left: Option<&str>, memory_killed| Ran {
            memory_killed,
            left: left.map(str::to_owned),
            exit: Some(0),
            ..Ran::default()
        };
        let refusal = |stage, ran: &Ran| match unmutated_passed(stage, ran) {
            Ok(n) => format!("passed {n}"),
            Err(Unjudged::Refused(why)) => why,
            Err(other) => other.to_string(),
        };
        assert_eq!(refusal(Stage::Passed(3), &ran(None, false)), "passed 3");
        assert!(
            refusal(Stage::Passed(3), &ran(Some("sleep ×1"), false))
                .ends_with("left sleep ×1 running unmutated: a test's own leak")
        );
        assert!(
            refusal(
                Stage::Failed(vec!["a u".to_owned()]),
                &ran(Some("sleep ×1"), false)
            )
            .ends_with("would read as caught:\na u")
        );
        assert!(refusal(Stage::TimedOut, &ran(None, false)).contains("past their limit"));
        assert!(refusal(Stage::Unviable, &ran(None, false)).contains("didn't build or run"));
        let killed = ran(None, true);
        assert!(
            refusal(stage_of(&killed, &[]), &killed)
                .contains("didn't finish unmutated (a test was killed at its memory cap)")
        );
        assert_eq!(notes_of(&ran(None, false)), Vec::<String>::new());
        assert_eq!(
            notes_of(&ran(Some("bazhen-holder ×2"), true)),
            ["left bazhen-holder ×2 running", "memory-killed"]
        );
    }

    #[test]
    fn refuses_an_unmutated_run_that_ended_early_with_the_end_of_what_the_run_said() {
        let ran = Ran {
            exit: Some(1),
            err: "capped: under the enclosing run's 6.0 GiB memory cap\n\
                  capped: couldn't start its scope: busy\n\
                  capped: peak 31 MiB of 6.0 GiB\n"
                .to_owned(),
            ..Ran::default()
        };
        let refused = match unmutated_passed(stage_of(&ran, &[]), &ran) {
            Err(Unjudged::Refused(why)) => why,
            other => panic!("not refused: {other:?}"),
        };
        assert!(
            refused.ends_with(
                "didn't finish unmutated (nextest exited 1 with no test failed), so passing \
                 under a mutant would mean nothing; the run said:\n  \
                 capped: couldn't start its scope: busy"
            ),
            "{refused}"
        );
    }

    #[test]
    fn prints_what_ran_on_a_survivor_and_what_failed_on_a_mutant_caught_under_only() {
        let failed = Stage::Failed(vec!["a u".to_owned(), "u.rs:9:5: boom".to_owned()]);
        assert_eq!(
            mutant_lines(
                "m",
                Verdict::Missed,
                Some(&Stage::Passed(3)),
                &["left 1 process(es) running".to_owned()],
                false
            ),
            ["missed\tm\t3 holder tests (left 1 process(es) running)"]
        );
        assert_eq!(
            mutant_lines("m", Verdict::Caught, Some(&failed), &[], true),
            ["caught\tm", "\ta u", "\tu.rs:9:5: boom"]
        );
        assert_eq!(
            mutant_lines("m", Verdict::Caught, Some(&failed), &[], false),
            ["caught\tm"]
        );
        assert_eq!(
            counts_line(
                Group::Signal,
                &[Verdict::Missed, Verdict::Caught, Verdict::Caught]
            ),
            "holder-mutants: signal: 3 mutants: caught 2, missed 1"
        );
    }

    #[test]
    fn its_macos_group_holds_every_module_lib_rs_compiles_only_on_macos_and_test_real_the_rest()
    -> std::io::Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let lib = fs::read_to_string(root.join(SRC).join("lib.rs"))?;
        let lines: Vec<&str> = lib.lines().map(str::trim).collect();
        let macos: Vec<String> = lines
            .windows(2)
            .filter(|w| w[0] == "#[cfg(target_os = \"macos\")]")
            .filter_map(|w| {
                let module = w[1]
                    .trim_start_matches("pub(crate) ")
                    .trim_start_matches("pub ");
                Some(format!(
                    "{}.rs",
                    module.strip_prefix("mod ")?.strip_suffix(';')?
                ))
            })
            .collect();
        assert_eq!(macos, MACOS_FILES);
        let args = fs::read_to_string(root.join("crates/bazhen-test-real/src/args.rs"))?;
        let listed = args
            .lines()
            .find_map(|l| l.strip_prefix("pub const MUTANT_GROUPS: "))
            .and_then(|l| l.split_once(" = ["))
            .map(|(_, names)| names.trim_end_matches("];").to_owned());
        let linux: Vec<String> = Group::ALL
            .into_iter()
            .filter(|g| g.compiled_only_on().is_none())
            .map(|g| format!("\"{g}\""))
            .collect();
        assert_eq!(listed, Some(linux.join(", ")));
        Ok(())
    }
}
