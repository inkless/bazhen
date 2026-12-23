//! falsify's vitest half: the branch's new TypeScript tests and corpus cases, run against the
//! base's source in a worktree of HEAD, and its Rust tests by the Rust half, in-process.
//!
//! A test that runs a Rust binary runs the base's, built in the worktree with the branch's Rust
//! reverted. For the breaks of such a test, falsify removes the base's binaries, builds HEAD's,
//! and rebuilds them under a break that changes their Rust. Every pnpm, vitest and cargo step runs
//! through `scripts/xtask.sh capped`, whose time cap is the step's limit, under a memory cap:
//! falsify sends no signal itself. A SIGINT, SIGTERM or SIGHUP stops the run once its current step
//! ends, and the worktree is removed.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use bazhen_rails::Env;

use crate::binaries::{
    Binaries, PROFILES, SHADOW, SHADOW_STEP, binaries_of, binary_inputs, cargo_errors,
    dep_info_sources, profile_of, workspace_bins,
};
use crate::calls::{Reader, Side};
use crate::changes::{
    Change, Counterparts, is_rust_input, is_shadow_input, is_test_file, is_web_test,
    leavable_test_files, parse_name_status, reverts_of,
};
use crate::guards::{
    BreakKind, BreakPlan, MAX_REBUILDING_BREAKS, Planned, breaks_of, guard_errors, planned,
    unused_controls,
};
use crate::new_tests::{FileSides, TestRef, changed_tests, unparsed_in};
use crate::related::{related_reverts, standards_readers};
use crate::renames::{
    Reading, applied_renames, left_after, rename_trailers, renamed_from, renamed_line, test_ref,
};
use crate::report::{Ended, Outcome, Report, Span, UNFINISHED, Written, no_output_reason};
use crate::rust_half::{
    self, Branch, Judgement, Unjudged, WORKTREE_PREFIX, cargo_config_refused, cargo_env, counted,
    git, isolated, run_timeout_ms, say, stop_on_signals, timeout_from, unless_stopped,
};
use crate::served::{ANSWER_WAIT, Served};
use crate::shard::{Assignment, Shard};
use crate::spread::MutantShare;
pub use crate::text::indented_tail;
use crate::text::printable;
use crate::verdicts::{
    ByName, Found, Judged, MovedCase, RenamedCase, set_aside_note, strays_error, told,
};
use crate::worktrees::{Worktree, sweep_stale};

mod guard_runs;
mod records;

pub use records::check_typescript;

/// Set to the repository a run judges, so a run something it ran started on it again refuses.
const JUDGING: &str = "BZ_FALSIFY_JUDGING";
/// Where falsify's reporter writes what each test came to as it ends.
const RESULTS_FILE_ENV: &str = "BZ_FALSIFY_RESULTS_FILE";
const VITEST_TIMEOUT_VAR: &str = "FALSIFY_VITEST_TIMEOUT_MS";
/// Each vitest run's limit, one project's judged files, unless the variable above sets one.
const VITEST_TIMEOUT_MS: u64 = 300_000;
const INSTALL_TIMEOUT_MS: u64 = 120_000;
/// Each cargo step's limit.
const CARGO_TIMEOUT_MS: u64 = 900_000;
/// The memory cap on each pnpm and vitest step, as on each of the Rust half's runs.
const RUN_MEMORY: &str = "8G";
/// Offline first: in the test container, the store the image fetched is all there is.
const INSTALL_MODES: [&str; 2] = ["--offline", "--prefer-offline"];
/// The reading server's time cap: the whole run's, as `make test-falsify` caps it.
const SERVE_TIME: &str = "120m";
const USAGE: &str = "usage: scripts/xtask.sh falsify [--base <ref>] [--shard <k>/<n> [--ledger \
                     <dir>]] | --by-base --base <ref> [--shard <k>/<n> [--ledger <dir>]] | \
                     --harness | gather <head|base> <dir>";

/// What a judging run was asked to judge.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Judging {
    /// The ref to judge against, or `None` for origin/main or main.
    pub base: Option<String>,
    /// The shard of the new Rust tests to judge (`crate::shard`), or `None` for all of them.
    pub shard: Option<Shard>,
    /// Where a shard writes its ledger (`crate::ledger`).
    pub ledger: Option<PathBuf>,
}

/// What a judging run came to: the code falsify exits with, the commit it judged, once it knew
/// it, and what its shards must agree on.
#[derive(Debug, Default)]
pub struct BranchJudged {
    pub code: u8,
    pub head: String,
    pub assignment: Assignment,
    /// What the shard's mutants came to, for gather to merge.
    pub mutants: Option<MutantShare>,
}

impl BranchJudged {
    fn ended(code: u8) -> Self {
        Self {
            code,
            ..Self::default()
        }
    }
}

/// The `--base`, `--shard` and `--ledger` a judging run was given, each at most once and a ledger
/// only with a shard, or why its arguments aren't a judging run's.
///
/// # Errors
///
/// The usage, when the arguments are anything else.
pub fn judge_args(args: &[OsString]) -> Result<Judging, String> {
    let mut judging = Judging::default();
    let mut rest = args.iter().map(|a| a.to_string_lossy());
    while let Some(flag) = rest.next() {
        let value = rest.next().filter(|v| !v.starts_with('-'));
        match (flag.as_ref(), value) {
            ("--base", Some(base)) if judging.base.is_none() => {
                judging.base = Some(base.into_owned());
            }
            ("--shard", Some(shard)) if judging.shard.is_none() => {
                judging.shard = Some(Shard::parse(&shard).ok_or_else(|| USAGE.to_owned())?);
            }
            ("--ledger", Some(dir)) if judging.ledger.is_none() => {
                judging.ledger = Some(PathBuf::from(dir.as_ref()));
            }
            _ => return Err(USAGE.to_owned()),
        }
    }
    if judging.ledger.is_some() && judging.shard.is_none() {
        return Err(USAGE.to_owned());
    }
    Ok(judging)
}

/// capped's own report at the end of what a step said: from the last line that opens one, so a
/// line the command itself printed is never taken for capped's.
fn capped_report(said: &str) -> Vec<&str> {
    let lines: Vec<&str> = said.lines().collect();
    lines
        .iter()
        .rposition(|l| {
            l.starts_with("capped: peak ") || l.starts_with("capped: under the enclosing run's ")
        })
        .and_then(|start| lines.get(start..))
        .map_or_else(Vec::new, <[&str]>::to_vec)
}

/// What a step's command itself said: `said`, less the note capped writes before it runs the
/// command, of a watchdog checking memory in place of systemd, and capped's report at the end.
fn command_said(said: &str) -> String {
    let lines: Vec<&str> = said.lines().collect();
    let end = lines.len().saturating_sub(capped_report(said).len());
    let noted = lines.first().is_some_and(|l| {
        l.starts_with("capped: ") && l.ends_with(", so a watchdog checks memory instead")
    });
    lines
        .get(usize::from(noted).min(end)..end)
        .unwrap_or_default()
        .join("\n")
}

/// Whether capped's report in `said` shows it stopped its command at its time cap.
fn hit_time_cap(said: &str) -> bool {
    capped_report(said)
        .iter()
        .any(|l| l.starts_with("capped: stopped at the ") && l.ends_with(" time cap"))
}

/// capped's line in `said` saying its memory cap ended the command, if it did.
fn memory_cap(said: &str) -> Option<String> {
    capped_report(said)
        .into_iter()
        .find(|l| {
            l.ends_with(" memory cap") && !l.starts_with("capped: under the enclosing run's ")
        })
        .map(str::to_owned)
}

/// The environment every step falsify runs gets: `isolated`'s.
fn step_env(env: &Env) -> Env {
    isolated(env)
}

/// A signal's name, as node gives it.
fn signal_name(signal: i32) -> String {
    match signal {
        1 => "SIGHUP".to_owned(),
        2 => "SIGINT".to_owned(),
        9 => "SIGKILL".to_owned(),
        15 => "SIGTERM".to_owned(),
        n => format!("signal {n}"),
    }
}

fn refused(why: String) -> Unjudged {
    Unjudged::Refused(why)
}

/// Says `line` on stdout, as falsify tells of what it judged.
fn tell(line: &str) {
    // Nothing is left to tell of a stdout that can't be written.
    let _ = writeln!(io::stdout(), "{line}");
}

/// A step's run: how it ended, whether it exited 0 within its time, and what it printed.
struct Logged {
    ended: Ended,
    ok: bool,
    /// What the command itself said, without capped's lines around it.
    said: String,
}

/// The repository judged, the commits judged and what is read of them.
struct Repo<'a> {
    top: PathBuf,
    rail_root: &'a Path,
    env: Env,
    base: String,
    head: String,
    shard: Option<Shard>,
    /// Each file read at a commit, by the commit and path.
    texts: RefCell<HashMap<(String, String), Option<String>>>,
    /// The first git failure of a read that can't return one, surfaced by [`Repo::checked`].
    failure: RefCell<Option<Unjudged>>,
    /// What the Rust half's shards must agree on, once it has judged.
    assignment: RefCell<Option<Assignment>>,
    mutants: RefCell<Option<MutantShare>>,
}

impl<'a> Repo<'a> {
    /// The repository at `top`, its commits `base` to `head` judged whole.
    fn new(top: PathBuf, rail_root: &'a Path, env: Env, base: String, head: String) -> Self {
        Self {
            top,
            rail_root,
            env,
            base,
            head,
            shard: None,
            texts: RefCell::new(HashMap::new()),
            failure: RefCell::new(None),
            assignment: RefCell::new(None),
            mutants: RefCell::new(None),
        }
    }
}

impl Repo<'_> {
    fn ran(&self, code: u8) -> BranchJudged {
        BranchJudged {
            code,
            head: self.head.clone(),
            assignment: self.assignment.take().unwrap_or_default(),
            mutants: self.mutants.take(),
        }
    }

    fn git(&self, args: &[&str]) -> Result<String, Unjudged> {
        git(args, &self.top, &self.env)
    }

    /// A file as the commit `rev` has it, or `None` where it has none. A git failure is kept
    /// for [`Repo::checked`], so an unreadable file is never taken for an absent one.
    fn text_at(&self, rev: &str, path: &str) -> Option<String> {
        let key = (rev.to_owned(), path.to_owned());
        if let Some(text) = self.texts.borrow().get(&key) {
            return text.clone();
        }
        let read = self
            .git(&["ls-tree", "-z", "--full-tree", rev, "--", path])
            .and_then(|listed| {
                if listed.is_empty() {
                    Ok(None)
                } else {
                    self.git(&["cat-file", "blob", &format!("{rev}:{path}")])
                        .map(Some)
                }
            });
        let text = match read {
            Ok(text) => text,
            Err(e) => {
                self.failure.borrow_mut().get_or_insert(e);
                None
            }
        };
        self.texts.borrow_mut().insert(key, text.clone());
        text
    }

    /// `value`, unless a read failed on the way to it.
    fn checked<T>(&self, value: T) -> Result<T, Unjudged> {
        self.failure.borrow_mut().take().map_or(Ok(value), Err)
    }

    /// A test file's two sides, by its path at HEAD.
    fn new_sides(&self, counterparts: &Counterparts, file: &str) -> FileSides {
        let at = counterparts.at_base(file);
        FileSides {
            file: file.to_owned(),
            base: self.text_at(&self.base, at),
            head: self.text_at(&self.head, file),
            counterpart: Some(at.to_owned()),
        }
    }

    /// A test file's two sides, by its path at the base.
    fn old_sides(&self, counterparts: &Counterparts, file: &str) -> FileSides {
        let at = counterparts.at_head(file);
        FileSides {
            file: file.to_owned(),
            base: self.text_at(&self.base, file),
            head: self.text_at(&self.head, at),
            counterpart: Some(at.to_owned()),
        }
    }

    /// Every file under standards/corpus/ at `rev`, by path, case file or not.
    fn corpus_at(&self, rev: &str) -> Result<BTreeMap<String, String>, Unjudged> {
        let listed = self.git(&[
            "ls-tree",
            "-r",
            "-z",
            "--name-only",
            rev,
            "--",
            CORPUS_FOLDER,
        ])?;
        let corpus = listed
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(|path| (path.to_owned(), self.text_at(rev, path).unwrap_or_default()))
            .collect();
        self.checked(corpus)
    }

    /// Runs `args`, a program and its arguments, in `dir` through capped, its output in
    /// `dir/<log>`.
    fn logged(
        &self,
        dir: &Path,
        args: &[&OsStr],
        log: &str,
        cap_ms: u64,
        env: &Env,
        own_scope: bool,
    ) -> Result<Logged, Unjudged> {
        let path = dir.join(log);
        let out = fs::File::create(&path)?;
        let mut command = crate::pinned::capped(self.rail_root, env)?;
        if own_scope {
            command.arg(bazhen_rails::OWN_SCOPE_FLAG);
        }
        let time = format!("{}s", cap_ms.div_ceil(1000));
        command.args(["--memory", RUN_MEMORY, "--time", &time, "--"]);
        command
            .args(args)
            .current_dir(dir)
            .env_clear()
            .envs(env)
            .stdin(Stdio::null())
            .stderr(out.try_clone()?)
            .stdout(out);
        unless_stopped()?;
        let status = command.status();
        unless_stopped()?;
        let said = fs::read_to_string(&path).unwrap_or_default();
        let timed_out = hit_time_cap(&said);
        let memory_cap = memory_cap(&said);
        let ended = match status {
            Ok(status) => Ended {
                timed_out,
                memory_cap,
                error: None,
                signal: status.signal().map(signal_name),
                code: status.code(),
            },
            Err(e) => Ended {
                timed_out,
                memory_cap,
                error: Some(e.to_string()),
                ..Ended::default()
            },
        };
        let ok = ended.code == Some(0) && !timed_out;
        Ok(Logged {
            ended,
            ok,
            said: command_said(&said),
        })
    }
}

/// What the branch's new tests are, before any runs.
struct Targets {
    changes: Vec<Change>,
    counterparts: Counterparts,
    messages: String,
    /// The new tests to judge.
    tests: Vec<TestRef>,
    /// Those of `tests` whose `Control:` line is matched by name for what they are, not what they
    /// run: the corpus's that can't be read ([`ByName::UnreadCorpus`]).
    by_name: BTreeSet<TestRef>,
    /// Those of `tests` with the lines of each call at HEAD that has their titles, where a run
    /// places their results.
    spans: BTreeMap<TestRef, Vec<Span>>,
    moved: Vec<MovedCase>,
    /// The corpus's cases whose one change is a path renamed, each run at the base.
    renamed: Vec<RenamedCase>,
    /// The base's test files a new test can have moved out of, by path.
    olds: BTreeMap<String, FileSides>,
}

impl Targets {
    /// The corpus cases that run at the base whatever the branch reverts: the moved and the
    /// renamed.
    fn at_base(&self) -> impl Iterator<Item = &TestRef> {
        (self.moved.iter().map(|m| &m.test)).chain(self.renamed.iter().map(|r| &r.test))
    }
}

/// Judges the branch checked out where it runs, against `judging`'s base or its merge base with
/// origin/main or main, and says what it found: the code falsify exits with. A shard past the
/// first judges only its share of the new Rust tests (`crate::shard`).
///
/// # Errors
///
/// What kept the branch from being judged, said as falsify says it.
pub fn judge_branch(
    rail_root: &Path,
    env: &Env,
    judging: &Judging,
) -> Result<BranchJudged, Unjudged> {
    let base = judging.base.as_deref();
    stop_on_signals()?;
    let mut env = from_root(env)?;
    let here = std::env::current_dir()?;
    let top = PathBuf::from(git(&["rev-parse", "--show-toplevel"], &here, &env)?.trim_end());
    // A test of falsify run in falsify's own worktree may start falsify again. Against a
    // throwaway repository that is the test; against the repository being judged it would judge
    // it again, in a worktree of its own, without end.
    let common = git(
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        &top,
        &env,
    )?;
    let repository = fs::canonicalize(common.trim_end())?.into_os_string();
    if env.get(&OsString::from(JUDGING)) == Some(&repository) {
        say(
            "falsify: a falsify run is already judging this repository, and something it ran \
             started falsify on it again. A test must start falsify only on a repository of its \
             own.",
        );
        return Ok(BranchJudged::ended(2));
    }
    env.insert(JUDGING.into(), repository);
    let head = git(&["rev-parse", "--verify", "HEAD^{commit}"], &top, &env)?
        .trim_end()
        .to_owned();
    let Some(base) = merge_base(&top, &env, base) else {
        say(&format!(
            "falsify: no merge base between HEAD and {}. Pass --base <ref> naming the branch this \
             one is based on; in a shallow clone, fetch the full history first.",
            base.unwrap_or("origin/main or main")
        ));
        return Ok(BranchJudged::ended(2));
    };
    sweep_stale(&top, &env)?;
    let reader = started_reader(rail_root, &env, &top)?;
    let repo = Repo {
        shard: judging.shard,
        ..Repo::new(top, rail_root, env, base, head)
    };
    let Some(found) = targets(&repo, &reader)? else {
        return Ok(repo.ran(1));
    };
    let code = judged(&repo, &reader, &found)?;
    Ok(repo.ran(code))
}

/// The reader of the tests of the repository at `top`, started.
fn started_reader(rail_root: &Path, env: &Env, top: &Path) -> Result<Served, Unjudged> {
    // Under capped, whose time cap ends a server that hangs: falsify signals nothing. Its cap is
    // the whole run's, as make test-falsify caps it.
    let mut serve = crate::pinned::capped(rail_root, &step_env(env))?;
    serve
        .args(["--memory", RUN_MEMORY, "--time", SERVE_TIME, "--", "node"])
        .arg(rail_root.join("scripts/falsify-serve.ts"))
        .arg("--serve")
        .current_dir(top)
        .env_clear()
        .envs(step_env(env));
    Ok(Served::start(serve, ANSWER_WAIT)?)
}

/// The caller's environment with a relative `TMPDIR` or `CARGO_HOME` made absolute, as every path
/// falsify reads is the repository root's, whatever folder it was run from.
pub(crate) fn from_root(env: &Env) -> Result<Env, Unjudged> {
    let here = std::env::current_dir()?;
    let mut env = env.clone();
    for name in ["TMPDIR", "CARGO_HOME"] {
        if let Some(value) = env.get_mut(&OsString::from(name))
            && !value.is_empty()
            && Path::new(value).is_relative()
        {
            *value = here.join(&*value).into_os_string();
        }
    }
    Ok(env)
}

/// Whether falsify judges Rust on the branch checked out in `here`: whether it changes a Rust
/// input since its merge base with `base`, as a judging run decides before its Rust half. CI
/// installs what only the Rust half runs, nextest, cargo-mutants and the shells, by this answer.
/// `None` when the branch has no merge base with `base`.
///
/// # Errors
///
/// A git command that failed, said as falsify says it.
pub fn judges_rust(here: &Path, env: &Env, base: &str) -> Result<Option<bool>, Unjudged> {
    let top = PathBuf::from(git(&["rev-parse", "--show-toplevel"], here, env)?.trim_end());
    let Some(merge_base) = merge_base(&top, env, Some(base)) else {
        return Ok(None);
    };
    Ok(Some(rust_changed(&changes_between(
        &top,
        env,
        &merge_base,
        "HEAD",
    )?)))
}

/// The changes from `base` to `head`, renames found.
fn changes_between(top: &Path, env: &Env, base: &str, head: &str) -> Result<Vec<Change>, Unjudged> {
    Ok(parse_name_status(&git(
        &["diff", "--name-status", "-z", "-M", base, head],
        top,
        env,
    )?))
}

/// The commit the branch is judged against: its merge base with `base`, or with origin/main
/// where that resolves, else main.
fn merge_base(top: &Path, env: &Env, base: Option<&str>) -> Option<String> {
    let resolves = |r: &str| {
        git(
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{r}^{{commit}}"),
            ],
            top,
            env,
        )
        .is_ok()
    };
    let target = base.unwrap_or(if resolves("origin/main") {
        "origin/main"
    } else {
        "main"
    });
    git(&["merge-base", target, "HEAD"], top, env)
        .ok()
        .map(|out| out.trim_end().to_owned())
}

/// The branch's new tests and moved cases, each `Renamed:` trailer applied, each said as it is
/// read; `None` when the corpus can't be judged at all, which it says.
fn targets(repo: &Repo<'_>, reader: &dyn Reader) -> Result<Option<Targets>, Unjudged> {
    let range = format!("{}..{}", repo.base, repo.head);
    let messages = repo.git(&["log", "--format=%B", &range])?;
    let changes = changes_between(&repo.top, &repo.env, &repo.base, &repo.head)?;
    let counterparts = Counterparts::of(&changes);
    let mut found: Vec<TestRef> = Vec::new();
    let mut by_name = BTreeSet::new();
    let mut spans = BTreeMap::new();
    // The corpus runner's tests are the corpus's cases; the calls in its source are how it runs
    // them, not tests of their own.
    let tests = changes
        .iter()
        .filter(|c| c.status != 'D' && is_test_file(&c.path) && c.path != CORPUS_TESTS);
    for t in tests {
        let sides = repo.checked(repo.new_sides(&counterparts, &t.path))?;
        let new = changed_tests(&sides, reader)?;
        if let Some(why) = new.unreadable {
            tell(&format!(
                "falsify: {}: {why}, so its new tests count as one whose title couldn't be read",
                t.path
            ));
        }
        found.extend(new.titles.iter().map(|title| TestRef::new(&t.path, title)));
        for (title, lines) in new.lines {
            spans.insert(TestRef::new(&t.path, &title), lines);
        }
    }
    let olds: BTreeMap<String, FileSides> = leavable_test_files(&changes)
        .into_iter()
        .map(|path| {
            let sides = repo.old_sides(&counterparts, &path);
            (path, sides)
        })
        .collect();
    let olds = repo.checked(olds)?;
    let Some((moved, renamed)) = corpus_cases(repo, reader, &changes, &olds, &mut found)? else {
        return Ok(None);
    };
    let unread_corpus = TestRef::new(CORPUS_TESTS, &unparsed_in(CORPUS_TESTS));
    if found.contains(&unread_corpus) {
        by_name.insert(unread_corpus);
    }
    let news = |file: &str| repo.new_sides(&counterparts, file);
    let applied = applied_renames(&found, &rename_trailers(&messages), &olds, &news, reader)?;
    let applied = repo.checked(applied)?;
    let (lines, targets) = left_after(&found, &applied);
    for line in lines {
        tell(&line);
    }
    Ok(Some(Targets {
        changes,
        counterparts,
        messages,
        tests: targets,
        by_name,
        spans,
        moved,
        renamed,
        olds,
    }))
}

/// The test file whose tests are the corpus's cases (`standards/corpus/<family>.toml`), each run
/// under its name.
const CORPUS_TESTS: &str = "scripts/standards-corpus.test.ts";
/// The folder of the case files.
const CORPUS_FOLDER: &str = "standards/corpus/";

/// The corpus cases that run at the base whatever the branch reverts: the moved and the renamed.
type AtBase = (Vec<MovedCase>, Vec<RenamedCase>);

/// The corpus cases the branch adds to `found`, and the moved and renamed ones, or `None` when
/// HEAD's corpus can't be judged, which it says.
fn corpus_cases(
    repo: &Repo<'_>,
    reader: &dyn Reader,
    changes: &[Change],
    olds: &BTreeMap<String, FileSides>,
    found: &mut Vec<TestRef>,
) -> Result<Option<AtBase>, Unjudged> {
    let (mut moved, mut renamed) = (Vec::new(), Vec::new());
    let corpus_changed = changes.iter().any(|c| {
        c.path.starts_with(CORPUS_FOLDER)
            || c.old_path
                .as_deref()
                .is_some_and(|p| p.starts_with(CORPUS_FOLDER))
    });
    if !corpus_changed {
        return Ok(Some((moved, renamed)));
    }
    if repo
        .checked(repo.text_at(&repo.head, CORPUS_TESTS))?
        .is_none()
    {
        say(&format!(
            "falsify: {CORPUS_FOLDER} changed, but HEAD has no {CORPUS_TESTS} to run its cases, so \
             none of them can be judged. Add the runner with the cases."
        ));
        return Ok(None);
    }
    let (base, head) = (repo.corpus_at(&repo.base)?, repo.corpus_at(&repo.head)?);
    let cases = match reader.corpus_cases(&base, &head, olds)? {
        Ok(cases) => cases,
        Err((Side::Head, why)) => {
            // One stray file would otherwise turn every case into one test, judged or controlled
            // once.
            say(&format!(
                "falsify: HEAD's {CORPUS_FOLDER} can't be read ({why}), so none of its cases can \
                 be judged. Make every file there a case file that parses."
            ));
            return Ok(None);
        }
        Err((Side::Base, why)) => {
            tell(&format!(
                "falsify: the base's corpus can't be read ({why}), so HEAD's new cases count as \
                 one test whose title couldn't be read"
            ));
            found.push(TestRef::new(CORPUS_TESTS, &unparsed_in(CORPUS_TESTS)));
            Vec::new()
        }
    };
    for c in cases {
        let t = TestRef::new(CORPUS_TESTS, &c.name);
        if let Some((from, to)) = c.renamed {
            renamed.push(RenamedCase { test: t, from, to });
            continue;
        }
        let why = c.refusal;
        let from = c.from.as_deref().and_then(test_ref);
        if let (Some(from), None) = (&from, &why) {
            moved.push(MovedCase {
                test: t,
                from: from.clone(),
            });
            continue;
        }
        if let (Some(why), Some(written)) = (&why, &c.from) {
            tell(&format!(
                "falsify: the case {} isn't moved from {written} ({why}), so it is judged",
                c.name
            ));
        }
        if !found.contains(&t) {
            found.push(t);
        }
    }
    Ok(Some((moved, renamed)))
}

/// The Rust binaries the tests to run reach, each by file, and those falsify builds for them.
#[derive(Default)]
struct Reached {
    /// By test file: only names a crate's manifest declares count.
    by_file: BTreeMap<String, Binaries>,
    /// Every binary a test to run reaches in a folder a profile fills, first reached first.
    wanted: Vec<String>,
    /// The tests whose `Control:` line is matched by name, as `Targets::by_name` holds them.
    by_name: BTreeSet<TestRef>,
    /// Where a run places each test's results, as `Targets::spans` holds them.
    spans: BTreeMap<TestRef, Vec<Span>>,
}

impl Reached {
    /// Whether the tests in `file` reach a Rust binary.
    fn reaches_binary(&self, file: &str) -> bool {
        !self.reached_from(file).is_empty()
    }

    /// Whether the tests in `file` read the protocol's shadow.
    fn reads_shadow(&self, file: &str) -> bool {
        self.by_file.get(file).is_some_and(|b| b.reads_shadow)
    }

    /// Whether any test to run reads the protocol's shadow.
    fn any_reads_shadow(&self) -> bool {
        self.by_file.values().any(|b| b.reads_shadow)
    }

    /// The binaries the tests in `file` name, in it or in a file it imports.
    fn direct(&self, file: &str) -> &[String] {
        self.by_file.get(file).map_or(&[], |b| b.direct.as_slice())
    }

    /// The binaries the tests in `file` reach.
    fn reached_from(&self, file: &str) -> &[String] {
        self.by_file.get(file).map_or(&[], |b| b.reached.as_slice())
    }

    /// The lines a run places `t`'s results on: none for a test placed by its title alone.
    fn spans(&self, t: &TestRef) -> &[Span] {
        self.spans.get(t).map_or(&[], Vec::as_slice)
    }

    /// Why a control of `t` is matched by name, so its break doesn't run, if it is.
    fn by_name(&self, t: &TestRef) -> Option<ByName> {
        self.by_name.contains(t).then_some(ByName::UnreadCorpus)
    }
}

/// The binaries each of `to_run` names or reaches at HEAD, with the tests `matched` by name.
fn reached_binaries(
    repo: &Repo<'_>,
    reader: &dyn Reader,
    to_run: &[&TestRef],
    matched: &BTreeSet<TestRef>,
) -> Result<Reached, Unjudged> {
    let listed = repo.git(&[
        "ls-tree",
        "-r",
        "-z",
        "--name-only",
        "--full-tree",
        &repo.head,
    ])?;
    let head_files: BTreeSet<&str> = listed.split('\0').filter(|p| !p.is_empty()).collect();
    let at_head = |path: &str| -> Option<String> {
        head_files
            .contains(path)
            .then(|| repo.text_at(&repo.head, path))
            .flatten()
    };
    let mut crates = BTreeSet::new();
    let mut manifests = Vec::new();
    for path in &head_files {
        let parts: Vec<&str> = path.split('/').collect();
        match parts.as_slice() {
            ["crates", _, "Cargo.toml"] => {
                crates.extend(reader.manifest_names(&at_head(path).unwrap_or_default())?);
            }
            ["apps" | "packages", dir, "package.json"] => {
                let folder = format!("{}/{dir}", parts.first().copied().unwrap_or_default());
                manifests.push((folder, at_head(path).unwrap_or_else(|| "{}".to_owned())));
            }
            _ => {}
        }
    }
    let exports = reader
        .exports(&manifests)?
        .map_err(|e| refused(format!("falsify: {e}")))?;
    let is_binary = |binary: &String| {
        binary
            .split_once('/')
            .is_some_and(|(_, name)| crates.contains(name))
    };
    let mut reached = Reached {
        by_name: matched.clone(),
        ..Reached::default()
    };
    for t in to_run {
        let found = binaries_of(&t.file, &at_head, &exports, reader)?;
        let binaries = Binaries {
            direct: found.direct.into_iter().filter(is_binary).collect(),
            reached: found.reached.into_iter().filter(is_binary).collect(),
            reads_shadow: found.reads_shadow,
        };
        // Only the binaries a judged test may run are built: a release build links each with LTO.
        for binary in &binaries.reached {
            if profile_of(binary).is_some() && !reached.wanted.contains(binary) {
                reached.wanted.push(binary.clone());
            }
        }
        reached.by_file.insert(t.file.clone(), binaries);
    }
    repo.checked(reached)
}

/// Says the branch has no new tests to judge, and the `Guard:` and `Control:` lines that name
/// none, and those of web tests: the code falsify exits with, 1 when any names none.
fn no_new_tests(base: &str, strays: &[String], set_aside: &[String]) -> u8 {
    let base: String = base.chars().take(12).collect();
    tell(&format!("falsify: no new tests between {base} and HEAD"));
    if let Some(note) = set_aside_note(set_aside) {
        tell(&note);
    }
    match strays_error(strays) {
        None => 0,
        Some(error) => {
            say(&error);
            1
        }
    }
}

/// The branch's breaks, each checked before anything runs, or why falsify refuses them all: a commit carries both kinds of line, or more commits carry a kind's break, or a
/// break that may rebuild a binary, than falsify runs. A control's break that names only tests
/// known to be matched by name doesn't run, so it doesn't count.
fn checked_breaks(
    repo: &Repo<'_>,
    reader: &dyn Reader,
    found: &Targets,
    reverts: &[Change],
    reached: &Reached,
) -> Result<Result<Planned, String>, Unjudged> {
    let log = repo.git(&[
        "log",
        "--format=%H%x00%B%x00",
        &format!("{}..{}", repo.base, repo.head),
    ])?;
    let mut planned = planned(&breaks_of(&log), &found.tests);
    if !planned.mixed.is_empty() {
        let mixed: Vec<String> = planned
            .mixed
            .iter()
            .map(|c| format!("  {}", c.get(..12).unwrap_or(c)))
            .collect();
        return Ok(Err(format!(
            "falsify: a commit's break is a guard's or a control's, which may break different \
             files, and these commits carry both Guard: and Control: lines. Give each kind a \
             commit of its own:\n{}",
            mixed.join("\n")
        )));
    }
    guard_runs::check_plans(repo, reader, &mut planned.plans, reverts, reached)?;
    for kind in [BreakKind::Guard, BreakKind::Control] {
        let breaks = planned
            .plans
            .iter()
            .filter(|p| p.kind == kind && !p.patch.is_empty())
            .filter(|p| {
                kind == BreakKind::Guard
                    || p.tests.is_empty()
                    || p.tests.iter().any(|t| reached.by_name(t).is_none())
            })
            .count();
        if breaks > kind.cap() {
            let (word, cap) = (kind.word(), kind.cap());
            return Ok(Err(format!(
                "falsify: {breaks} commits carry a {word}'s break, and falsify runs at most {cap}. \
                 Give the {word}s of tests that break the same code one commit."
            )));
        }
    }
    let rebuilding = planned
        .plans
        .iter()
        .filter(|p| p.may_rebuild(&|t| reached.reaches_binary(&t.file)))
        .count();
    if rebuilding > MAX_REBUILDING_BREAKS {
        return Ok(Err(format!(
            "falsify: {rebuilding} commits carry a break of the Rust a binary a test runs is built \
             from, and falsify rebuilds a binary for at most {MAX_REBUILDING_BREAKS}, guards' \
             and controls' together. A commit's lines may name several tests, so name each \
             test one break fails in that break's commit."
        )));
    }
    Ok(Ok(planned))
}

/// Judges what `found` holds, and says what it came to: the code falsify exits with.
fn judged(repo: &Repo<'_>, reader: &dyn Reader, found: &Targets) -> Result<u8, Unjudged> {
    if repo.shard.is_some_and(|shard| !shard.is_first()) {
        return rust_share(repo, found);
    }
    let to_run: Vec<&TestRef> = found.tests.iter().chain(found.at_base()).collect();
    let mut reached = reached_binaries(repo, reader, &to_run, &found.by_name)?;
    reached.spans.clone_from(&found.spans);
    // Before any test runs, Rust's included: the TS side would refuse after the mutants had run.
    // The shadow is the Rust's output as a binary is, and generated from HEAD's Rust beside the
    // base's committed schema it would be neither side's.
    let rust = !reached.wanted.is_empty() || reached.any_reads_shadow();
    let reverts = reverts_of(&found.changes, rust);
    let checked = checked_breaks(repo, reader, found, &reverts, &reached)?;
    let Ok(planned) = checked.map_err(|why| say(&why)) else {
        return Ok(1);
    };
    let plans = &planned.plans;
    // A control of a test matched by name doesn't run: a run here would see the base's binaries,
    // or find no result under its title.
    let controls_run = plans.iter().any(|p| {
        p.kind == BreakKind::Control && p.tests.iter().any(|t| reached.by_name(t).is_none())
    });
    let rust = if rust_changed(&found.changes) {
        rust_judged(repo)?
    } else {
        Judgement::default()
    };
    let rust_timeout_ms = run_timeout_ms(&repo.env)?;
    let rust_paths: Vec<&str> = (rust.verdicts.iter().map(|v| &v.test))
        .chain(&rust.elsewhere)
        .chain(&rust.deferred)
        .map(|t| t.path.as_str())
        .collect();
    let strays = planned.strays(&rust_paths);
    if to_run.is_empty()
        && rust.verdicts.is_empty()
        && rust.skipped.is_empty()
        && rust.elsewhere.is_empty()
        && rust.deferred.is_empty()
    {
        return Ok(no_new_tests(&repo.base, &strays, &planned.set_aside));
    }
    let mut results = Judged::of_rust(&rust);
    let (mut unmoved, mut renamed_passed) = (Vec::new(), Vec::new());
    if to_run.is_empty() {
        // Only Rust tests, judged already.
    } else if reverts.is_empty()
        && found.at_base().next().is_none()
        && !controls_run
        && !found.tests.iter().any(|t| is_web_test(&t.file))
    {
        results.extend(found.tests.iter().map(|t| Judged {
            by_name: reached.by_name(t),
            ..Judged::new(t.clone(), Outcome::Invalid)
        }));
    } else {
        let ran = in_worktree(repo, reader, found, &reverts, &reached, plans)?;
        results.extend(ran.results);
        unmoved = ran.unmoved;
        renamed_passed = ran.renamed;
    }
    for r in results.iter_mut().filter(|r| !r.rust) {
        r.runs_binary = reached.reaches_binary(&r.test.file);
    }
    let mut renames = BTreeMap::new();
    let olds: Vec<&FileSides> = found.olds.values().collect();
    for r in results
        .iter()
        .filter(|r| !r.rust && matches!(r.outcome, Outcome::Survived | Outcome::Invalid))
    {
        let sides = repo.new_sides(&found.counterparts, &r.test.file);
        if let Some(from) = renamed_from(&sides, &r.test.title, &olds, reader)? {
            renames.insert(
                r.test.clone(),
                renamed_line(&Reading {
                    from,
                    to: r.test.clone(),
                }),
            );
        }
    }
    let renames = repo.checked(renames)?;
    let unguarded = guard_errors(plans, &results);
    let unused = unused_controls(plans, &results);
    let told = told(&Found {
        base: &repo.base,
        results: &results,
        moved: &found.moved,
        unmoved: &unmoved,
        renamed: &renamed_passed,
        rust: &rust,
        rust_timeout_ms,
        messages: &found.messages,
        reverted: !reverts.is_empty(),
        renames: &renames,
        unguarded: &unguarded,
        strays: &strays,
        unused: &unused,
        set_aside: &planned.set_aside,
    });
    for line in &told.out {
        tell(line);
    }
    for line in &told.err {
        say(line);
    }
    Ok(told.code)
}

/// A shard past the first's judging: its share of the branch's new Rust tests alone. The first
/// shard judges the TypeScript and says what falsify says of the branch as a whole.
/// The Rust half's judgement of `repo`'s branch, keeping the shard's assignment for its ledger.
fn rust_judged(repo: &Repo<'_>) -> Result<Judgement, Unjudged> {
    let rust = rust_half::judge(&Branch {
        top: repo.top.clone(),
        rail_root: repo.rail_root.to_owned(),
        base: repo.base.clone(),
        head: repo.head.clone(),
        env: repo.env.clone(),
        shard: repo.shard,
    })?;
    repo.assignment.replace(rust.assignment.clone());
    repo.mutants.replace(rust.mutants.clone());
    for t in &rust.deferred {
        say(&format!(
            "falsify: {} is the mutants' to judge: the shards' mutants judge it together, as \
             falsify gather merges them",
            t.key()
        ));
    }
    Ok(rust)
}

fn rust_share(repo: &Repo<'_>, found: &Targets) -> Result<u8, Unjudged> {
    if !rust_changed(&found.changes) {
        tell("falsify: no new Rust test is this shard's to judge");
        return Ok(0);
    }
    let rust = rust_judged(repo)?;
    if rust.verdicts.is_empty() {
        return Ok(0);
    }
    let told = told(&Found {
        base: &repo.base,
        results: &Judged::of_rust(&rust),
        moved: &[],
        unmoved: &[],
        renamed: &[],
        rust: &rust,
        rust_timeout_ms: run_timeout_ms(&repo.env)?,
        messages: &found.messages,
        reverted: false,
        renames: &BTreeMap::new(),
        unguarded: &[],
        strays: &[],
        unused: &[],
        set_aside: &[],
    });
    for line in &told.out {
        tell(line);
    }
    for line in &told.err {
        say(line);
    }
    Ok(told.code)
}

/// Whether the branch changes anything the Rust half reads.
fn rust_changed(changes: &[Change]) -> bool {
    changes.iter().any(|c| c.paths().any(is_rust_input))
}

/// What the runs in the worktree came to.
struct Ran {
    results: Vec<Judged>,
    unmoved: Vec<(MovedCase, Option<String>)>,
    /// The renamed cases the base's check passes.
    renamed: Vec<RenamedCase>,
}

/// TMPDIR, or the system's temp dir.
pub(crate) fn tmp_dir(env: &Env) -> PathBuf {
    env.get(&OsString::from("TMPDIR"))
        .filter(|t| !t.is_empty())
        .map_or_else(std::env::temp_dir, PathBuf::from)
}

/// `prefix`, then this process and the time, for a folder of its own.
pub(crate) fn fresh_name(prefix: &str) -> String {
    format!(
        "{prefix}{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos())
    )
}

/// A fresh folder for a worktree, under TMPDIR.
pub(crate) fn fresh_dir(env: &Env) -> PathBuf {
    tmp_dir(env).join(fresh_name(WORKTREE_PREFIX))
}

/// The paths `reverts` put back, each change's old path too.
fn reverted_paths(reverts: &[Change]) -> Vec<String> {
    reverts
        .iter()
        .flat_map(|c| std::iter::once(c.path.clone()).chain(c.old_path.clone()))
        .collect()
}

/// Every file at HEAD.
fn head_files(repo: &Repo<'_>) -> Result<Vec<String>, Unjudged> {
    let listed = repo.git(&[
        "ls-tree",
        "-r",
        "-z",
        "--name-only",
        "--full-tree",
        &repo.head,
    ])?;
    Ok(listed
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect())
}

/// The standards files at HEAD that read a test's files, as `related_reverts` takes them.
fn head_readers(repo: &Repo<'_>, reader: &dyn Reader) -> Result<Vec<String>, Unjudged> {
    let read = |path: &str| repo.text_at(&repo.head, path);
    let readers = standards_readers(&head_files(repo)?, &read, reader)?;
    repo.checked(readers)
}

/// Runs the new tests in a worktree of HEAD with `reverts` put back as the base has them, and the
/// base's build of each binary `reached` wants, and judges each, then runs the breaks of `plans`
/// on HEAD. With nothing to revert, the worktree stays at HEAD and only the moved and renamed
/// cases and the breaks run there.
fn in_worktree(
    repo: &Repo<'_>,
    reader: &dyn Reader,
    found: &Targets,
    reverts: &[Change],
    reached: &Reached,
    plans: &[BreakPlan],
) -> Result<Ran, Unjudged> {
    let worktree = Worktree::add(&repo.top, &repo.env, &fresh_dir(&repo.env), &repo.head)?;
    let dir = worktree.dir.clone();
    let in_dir = |args: &[&str]| git(args, &dir, &repo.env);
    // `git rm` also removes the folders it empties.
    let remove = |path: &str| in_dir(&["rm", "--quiet", "--force", "--", path]);
    for c in reverts {
        match (c.status, c.old_path.as_deref()) {
            ('A' | 'C', _) => {
                remove(&c.path)?;
            }
            ('R', Some(old)) if !old.is_empty() => {
                remove(&c.path)?;
                in_dir(&["checkout", &repo.base, "--", old])?;
            }
            _ => {
                in_dir(&["checkout", &repo.base, "--", &c.path])?;
            }
        }
    }
    install(repo, &dir)?;
    // With nothing reverted, a binary built here would be HEAD's, and no test that runs one runs.
    let built = if reached.wanted.is_empty() || reverts.is_empty() {
        Built::new()
    } else {
        build_binaries(repo, &dir, &reached.wanted, Whose::Base)?.0
    };
    if reached.any_reads_shadow() {
        let side = if reverts.is_empty() {
            Whose::Head
        } else {
            Whose::Base
        };
        generate_shadow(repo, &dir, side)?;
    }
    let env = step_env(&repo.env);
    let cap_ms = timeout_from(&repo.env, VITEST_TIMEOUT_VAR, VITEST_TIMEOUT_MS)?;
    let controlled = |t: &TestRef| {
        plans
            .iter()
            .any(|p| p.kind == BreakKind::Control && p.tests.contains(t))
    };
    let moved: Vec<&TestRef> = found.at_base().collect();
    let in_worktree: Vec<&TestRef> = found
        .tests
        .iter()
        .filter(|t| !reverts.is_empty() || controlled(t) || is_web_test(&t.file))
        .chain(moved.iter().copied())
        .collect();
    let projects = listed_projects(repo, reader, &dir, &in_worktree, (cap_ms, &env))?;
    let runs = Runs {
        repo,
        reader,
        dir: &dir,
        env: &env,
        cap_ms,
    };
    // With nothing reverted, a new test run here would only repeat HEAD, and each is INVALID.
    let judged_runs = if reverts.is_empty() {
        in_projects(&projects, &|file| moved.iter().any(|t| t.file == file))
    } else {
        projects.clone()
    };
    let (report, unreported) = runs.run_projects(&judged_runs, "", "")?;
    let mut ran = verdicts_of(
        repo,
        reader,
        found,
        &Setup {
            reverts,
            dir: &dir,
            reached,
            built: &built,
        },
        &report,
        &unreported,
    )?;
    for r in &mut ran.results {
        r.by_name = reached.by_name(&r.test);
    }
    guard_runs::run_breaks(&runs, plans, &mut ran.results, (reached, &built), &projects)?;
    drop(worktree);
    Ok(ran)
}

/// Of `projects`, each project's files that `pick` takes, and only the projects left with some.
fn in_projects(
    projects: &[(String, Vec<String>)],
    pick: &dyn Fn(&str) -> bool,
) -> Vec<(String, Vec<String>)> {
    projects
        .iter()
        .filter_map(|(project, in_project)| {
            let these: Vec<String> = in_project.iter().filter(|f| pick(f)).cloned().collect();
            (!these.is_empty()).then(|| (project.clone(), these))
        })
        .collect()
}

/// Each binary a build made, as `<profile>/<name>`, and the files it was built from.
type Built = BTreeMap<String, Vec<String>>;

/// Whose binaries a build makes: the base's, for the tests judged by reverting, or HEAD's, for
/// their breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Whose {
    Base,
    Head,
}

impl Whose {
    /// Its binaries, as falsify names them.
    fn binaries(self) -> &'static str {
        match self {
            Self::Base => "the base's binaries",
            Self::Head => "HEAD's binaries",
        }
    }

    /// Its shadow, as falsify names it.
    fn shadow(self) -> &'static str {
        match self {
            Self::Base => "the base's protocol shadow",
            Self::Head => "HEAD's protocol shadow",
        }
    }

    /// One of its binaries, as falsify names it.
    fn one(self) -> &'static str {
        match self {
            Self::Base => "a base binary",
            Self::Head => "a HEAD binary",
        }
    }

    /// What falsify can't know of a binary whose sources it can't tell.
    fn unknown(self) -> &'static str {
        match self {
            Self::Base => "the reverts it covers are unknown",
            Self::Head => "the Rust a break of it may change is unknown",
        }
    }

    /// What the tests that run a binary can't have when its binaries don't build.
    fn unjudged(self) -> &'static str {
        match self {
            Self::Base => "can't be judged against the base's",
            Self::Head => "can't have their breaks run",
        }
    }
}

/// What a worktree's runs ran on: the changes put back as the base had them, the worktree, the
/// binaries its tests reach and those built for them.
struct Setup<'a> {
    reverts: &'a [Change],
    dir: &'a Path,
    reached: &'a Reached,
    built: &'a Built,
}

/// The verdict of each new test, from what the runs in the worktree `setup` describes reported,
/// each moved case the base's check doesn't pass, and each renamed case it does.
fn verdicts_of(
    repo: &Repo<'_>,
    reader: &dyn Reader,
    found: &Targets,
    setup: &Setup<'_>,
    report: &Report,
    unreported: &BTreeMap<String, String>,
) -> Result<Ran, Unjudged> {
    let Setup {
        reverts,
        dir,
        reached,
        built,
    } = *setup;
    let reverted = reverted_paths(reverts);
    let packages = workspace_packages(dir);
    let readers = head_readers(repo, reader)?;
    let mut results = Vec::new();
    for t in &found.tests {
        if reverts.is_empty() {
            results.push(Judged::new(t.clone(), Outcome::Invalid));
            continue;
        }
        let spans = reached.spans(t);
        let outcome = report.classify(&t.file, &t.title, spans);
        let failure = if outcome == Outcome::Survived {
            None
        } else {
            report.failure_line(&t.file, &t.title, spans)
        };
        let source = fs::read_to_string(dir.join(&t.file)).map_err(|e| {
            refused(format!(
                "falsify: couldn't read {} in the temporary worktree: {e}",
                t.file
            ))
        })?;
        let binaries = reached.by_file.get(&t.file).cloned().unwrap_or_default();
        let shadow_inputs = reverted
            .iter()
            .filter(|r| binaries.reads_shadow && is_shadow_input(r))
            .cloned();
        let inputs: Vec<String> = binaries
            .direct
            .iter()
            .flat_map(|b| built.get(b).cloned().unwrap_or_default())
            .chain(shadow_inputs)
            .collect();
        let refs = reader.refs(&t.file, &source)?;
        let related = related_reverts(&refs, &reverted, &packages, &inputs, &readers);
        if outcome == Outcome::Survived && related.is_empty() {
            results.push(Judged {
                unrelated: true,
                ..Judged::new(t.clone(), Outcome::Invalid)
            });
            continue;
        }
        // The binary's absence failed it.
        let unbuilt: Vec<String> = binaries
            .reached
            .into_iter()
            .filter(|b| !built.contains_key(b))
            .collect();
        if outcome == Outcome::Killed && !unbuilt.is_empty() {
            results.push(Judged {
                unbuilt,
                failure,
                ..Judged::new(t.clone(), Outcome::Invalid)
            });
            continue;
        }
        // Keyed by file: a file in two projects may have its verdict from the other's report.
        let no_report = (outcome == Outcome::Invalid && !report.finished(&t.file, &t.title, spans))
            .then(|| unreported.get(&t.file).cloned())
            .flatten();
        results.push(Judged {
            no_report,
            failure,
            ..Judged::new(t.clone(), outcome)
        });
    }
    let unmoved = unmoved_cases(found, report, unreported);
    let renamed = renamed_cases(found, report, unreported, !reverts.is_empty(), &mut results);
    Ok(Ran {
        results,
        unmoved,
        renamed,
    })
}

/// Each moved case the base's check doesn't pass, with what failed it. A moved case is the base's
/// test as data: the base's check must pass it as it passed that.
fn unmoved_cases(
    found: &Targets,
    report: &Report,
    unreported: &BTreeMap<String, String>,
) -> Vec<(MovedCase, Option<String>)> {
    let mut unmoved = Vec::new();
    for m in &found.moved {
        let (file, title) = (&m.test.file, &m.test.title);
        if report.classify(file, title, &[]) == Outcome::Survived {
            continue;
        }
        let failure = match report.failure_line(file, title, &[]) {
            Some(line) => Some(line),
            None if report.finished(file, title, &[]) => None,
            None => unreported.get(file).cloned(),
        };
        unmoved.push((m.clone(), failure));
    }
    unmoved
}

/// The renamed cases the base's check passes. A renamed case checks what the base's case did only
/// if the base's check passes it. If it doesn't, the branch changed how the check treats the new
/// path, so the case is new: its verdict goes to `results`, KILLED only when `reverted`, since
/// with nothing reverted the base's check is HEAD's.
fn renamed_cases(
    found: &Targets,
    report: &Report,
    unreported: &BTreeMap<String, String>,
    reverted: bool,
    results: &mut Vec<Judged>,
) -> Vec<RenamedCase> {
    let mut renamed = Vec::new();
    for r in &found.renamed {
        let (file, title) = (&r.test.file, &r.test.title);
        let outcome = report.classify(file, title, &[]);
        if outcome == Outcome::Survived {
            renamed.push(r.clone());
            continue;
        }
        let killed = outcome == Outcome::Killed && reverted;
        let no_report = (!killed && !report.finished(file, title, &[]))
            .then(|| unreported.get(file).cloned())
            .flatten();
        let note = no_report
            .is_none()
            .then(|| format!(" (its path {} is {}, and the base fails it)", r.from, r.to));
        let outcome = if killed {
            Outcome::Killed
        } else {
            Outcome::Invalid
        };
        results.push(Judged {
            note,
            no_report,
            failure: report.failure_line(file, title, &[]),
            ..Judged::new(r.test.clone(), outcome)
        });
    }
    renamed
}

/// What a cargo step through capped came to: whether it exited 0 within its time, whether capped
/// stopped it at its time cap, its stdout, and what its command said on stderr.
struct Cargo {
    ok: bool,
    timed_out: bool,
    memory_cap: Option<String>,
    out: String,
    said: String,
}

/// Runs `cargo <args>` in the worktree `dir` through capped, its stdout in `dir/<out>` and its
/// stderr in `dir/<err>`.
fn cargo(
    repo: &Repo<'_>,
    dir: &Path,
    args: &[&str],
    out: &str,
    err: &str,
) -> Result<Cargo, Unjudged> {
    let time = format!("{}s", CARGO_TIMEOUT_MS.div_ceil(1000));
    let cargo_env = cargo_env(&repo.top, &repo.env);
    let mut command = crate::pinned::capped(repo.rail_root, &cargo_env)?;
    command.args(["--memory", RUN_MEMORY, "--time", &time, "--", "cargo"]);
    command
        .args(args)
        .current_dir(dir)
        .env_clear()
        .envs(cargo_env)
        .stdin(Stdio::null())
        .stdout(fs::File::create(dir.join(out))?)
        .stderr(fs::File::create(dir.join(err))?);
    unless_stopped()?;
    let status = command.status()?;
    unless_stopped()?;
    let said = fs::read_to_string(dir.join(err)).unwrap_or_default();
    let timed_out = hit_time_cap(&said);
    Ok(Cargo {
        ok: status.success() && !timed_out,
        timed_out,
        memory_cap: memory_cap(&said),
        out: fs::read_to_string(dir.join(out)).unwrap_or_default(),
        said: command_said(&said),
    })
}

/// Calls `each` with the folder and name of every dep-info file at the top of the profile
/// folders under `target`.
fn each_dep_info(target: &Path, mut each: impl FnMut(&Path, &str)) {
    for (folder, _) in PROFILES {
        let folder = target.join(folder);
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str()
                && Path::new(name).extension().is_some_and(|e| e == "d")
            {
                each(&folder, name);
            }
        }
    }
}

/// Each binary `cargo metadata` lists in the workspace in the worktree `dir`, `side`'s, mapped to
/// its package.
fn listed_bins(
    repo: &Repo<'_>,
    dir: &Path,
    side: Whose,
) -> Result<BTreeMap<String, String>, Unjudged> {
    let listing = [
        "metadata",
        "--no-deps",
        "--format-version",
        "1",
        "--offline",
    ];
    let listed = cargo(
        repo,
        dir,
        &listing,
        "falsify-metadata.json",
        "falsify-metadata.log",
    )?;
    if listed.ok {
        serde_json::from_str(&listed.out)
            .map_err(|e| e.to_string())
            .and_then(|metadata| workspace_bins(&metadata))
    } else if let Some(line) = listed.memory_cap {
        Err(format!("its memory cap ended it: {line}"))
    } else {
        Err("it failed".to_owned())
    }
    .map_err(|why| {
        refused(format!(
            "falsify: `cargo metadata` couldn't list {} ({why}), so the tests that run one \
             can't be judged.",
            side.binaries()
        ))
    })
}

/// A build that failed: what falsify says when no test that runs a binary can be judged, and why
/// it failed, in one line.
struct Unbuilt {
    said: String,
    cause: String,
}

/// Builds the binaries `names` of the packages `bins` maps them to, with the cargo `profile`, in
/// the worktree `dir`, as `side`'s: `None` once they built.
fn build_profile(
    repo: &Repo<'_>,
    dir: &Path,
    (profile, side): (&str, Whose),
    names: &[String],
    bins: &BTreeMap<String, String>,
) -> Result<Option<Unbuilt>, Unjudged> {
    let mut packages: Vec<&str> = Vec::new();
    for name in names {
        if let Some(package) = bins.get(name)
            && !packages.contains(&package.as_str())
        {
            packages.push(package);
        }
    }
    let mut args = vec!["build", "--quiet", "--locked", "--profile", profile];
    args.extend(packages.iter().flat_map(|p| ["-p", p]));
    args.extend(names.iter().flat_map(|name| ["--bin", name.as_str()]));
    let out = format!("falsify-build-{profile}.out");
    let ran = cargo(
        repo,
        dir,
        &args,
        &out,
        &format!("falsify-build-{profile}.log"),
    )?;
    if ran.ok {
        return Ok(None);
    }
    Ok(Some(Unbuilt {
        said: format!(
            "falsify: `cargo {}` failed in the temporary worktree, so the tests that run a binary \
             {}: {}\nThe end of what it said:\n{}",
            args.join(" "),
            side.unjudged(),
            build_failure(&ran),
            indented_tail(&ran.said)?
        ),
        cause: build_cause(&ran),
    }))
}

/// Why a cargo build `ran` failed, in one line: its time cap, its memory cap, or the first error
/// cargo named and how many more it did.
fn build_cause(ran: &Cargo) -> String {
    let errors: Vec<String> = cargo_errors(&ran.said).into_iter().map(printable).collect();
    match errors.split_first() {
        Some((first, rest)) if !ran.timed_out && ran.memory_cap.is_none() => {
            if rest.is_empty() {
                format!("cargo said: {first}")
            } else {
                format!("cargo said: {first}, and {} more", rest.len())
            }
        }
        _ => build_failure(ran),
    }
}

/// Why a cargo build `ran` failed: its time cap, its memory cap, or the errors cargo named.
fn build_failure(ran: &Cargo) -> String {
    let errors: Vec<String> = cargo_errors(&ran.said).into_iter().map(printable).collect();
    if ran.timed_out {
        format!("it timed out after {} s", CARGO_TIMEOUT_MS / 1000)
    } else if let Some(line) = &ran.memory_cap {
        format!("its memory cap ended it ({line})")
    } else if errors.is_empty() {
        "it named no cargo error".to_owned()
    } else {
        let lines: Vec<String> = errors.iter().map(|l| format!("  {l}")).collect();
        format!("cargo said:\n{}", lines.join("\n"))
    }
}

/// Copies the binary `from` to `to`, its folder made if need be, by a copy beside `to` renamed over
/// it: a durable process a test left may still run the old one, whose file can't be written.
fn copy_replacing(from: &Path, to: &Path) -> io::Result<()> {
    let (Some(folder), Some(name)) = (to.parent(), to.file_name()) else {
        return Err(io::Error::other(format!("{} names no file", to.display())));
    };
    fs::create_dir_all(folder)?;
    let mut temporary = OsString::from(".");
    temporary.push(name);
    temporary.push(format!(".{}", fresh_name("falsify-copy-")));
    let temporary = folder.join(temporary);
    // fs::copy copies the permission bits too.
    let copied = fs::copy(from, &temporary).and_then(|_| fs::rename(&temporary, to));
    if copied.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    copied
}

/// Each binary with a dep-info file under `target`, `side`'s, copied to the worktree `dir`'s own
/// `target/`, with what it was built from.
///
/// # Errors
///
/// A binary couldn't be copied, or its dep-info names no file of the worktree's crates, so what it
/// was built from is unknown.
fn copied_builds(dir: &Path, target: &Path, side: Whose) -> Result<Built, Unjudged> {
    let root = dir.canonicalize()?;
    let root_text = root.to_string_lossy();
    let mut built = Built::new();
    let mut unknown: Option<PathBuf> = None;
    let mut copied: io::Result<()> = Ok(());
    each_dep_info(target, |folder, name| {
        let bin = name.trim_end_matches(".d");
        let binary = folder.join(bin);
        if !binary.exists() || copied.is_err() {
            return;
        }
        let text = fs::read_to_string(folder.join(name)).unwrap_or_default();
        let sources = dep_info_sources(&text, &root_text);
        // None when a cargo config sets build.dep-info-basedir, which makes the paths relative.
        if !sources.iter().any(|s| s.starts_with("crates/")) && unknown.is_none() {
            unknown = Some(folder.join(name));
        }
        let profile = folder.file_name().unwrap_or_default().to_string_lossy();
        let named = format!("{profile}/{bin}");
        copied = copy_replacing(&binary, &dir.join("target").join(&named));
        built.insert(named, binary_inputs(&sources));
    });
    copied?;
    match unknown {
        Some(unknown) => Err(refused(format!(
            "falsify: cargo's record of what {} was built from, {}, names no file under \
             {root_text}/crates, so {} and no test can be judged.",
            side.one(),
            unknown.display(),
            side.unknown()
        ))),
        None => Ok(built),
    }
}

/// What a build of binaries asks cargo for: each profile's folder, the cargo profile that fills
/// it and the binaries wanted there, and the package each binary of the workspace is a binary of.
#[derive(Debug, Default, Clone)]
struct BuildPlan {
    profiles: Vec<(&'static str, &'static str, Vec<String>)>,
    bins: BTreeMap<String, String>,
}

impl BuildPlan {
    /// The plan that builds `wanted` (`<profile>/<name>`), those of them the workspace has, whose
    /// binaries `bins` lists: a binary the workspace doesn't have isn't built, and a test that runs
    /// it gets no verdict.
    fn of(wanted: &[String], bins: BTreeMap<String, String>) -> Self {
        let profiles = PROFILES
            .iter()
            .map(|(folder, profile)| {
                let names: Vec<String> = wanted
                    .iter()
                    .filter_map(|w| w.strip_prefix(folder)?.strip_prefix('/'))
                    .filter(|name| bins.contains_key(*name))
                    .map(str::to_owned)
                    .collect();
                (*folder, *profile, names)
            })
            .filter(|(_, _, names)| !names.is_empty())
            .collect();
        Self { profiles, bins }
    }
}

/// Builds `wanted` (`<profile>/<name>`) in the worktree `dir`, as it holds `side`'s source, those
/// its workspace has, with `cargo build`, copies each one to the worktree's own `target/`, and
/// returns them with what each was built from, and the plan that built them.
///
/// # Errors
///
/// Why no test can be judged against a binary that is `side`'s: cargo couldn't list or build
/// them, or left no record of what they were built from.
fn build_binaries(
    repo: &Repo<'_>,
    dir: &Path,
    wanted: &[String],
    side: Whose,
) -> Result<(Built, BuildPlan), Unjudged> {
    let doing = format!("builds {}", side.binaries());
    if let Some(refused) = cargo_config_refused(dir, &repo.env, &doing) {
        return Err(refused);
    }
    let plan = BuildPlan::of(wanted, listed_bins(repo, dir, side)?);
    match build_planned(repo, dir, &plan, side)? {
        Ok(built) => Ok((built, plan)),
        Err(unbuilt) => Err(refused(unbuilt.said)),
    }
}

/// Builds what `plan` asks for in the worktree `dir`, as it holds `side`'s source, and copies each
/// binary cargo built to the worktree's own `target/`: what each was built from, or why cargo
/// failed, when it did, with nothing copied.
///
/// # Errors
///
/// Cargo left no record of what a binary was built from, or one couldn't be copied.
fn build_planned(
    repo: &Repo<'_>,
    dir: &Path,
    plan: &BuildPlan,
    side: Whose,
) -> Result<Result<Built, Unbuilt>, Unjudged> {
    let target = repo.top.join("target/falsify");
    // Cargo writes a binary's dep-info on every build, a no-op one included, so the ones that come
    // back mark what this run built; one left by an earlier run would name another worktree's
    // files. One that can't be removed is read as this run's, and names no file of its worktree.
    each_dep_info(&target, |folder, name| {
        let _ = fs::remove_file(folder.join(name));
    });
    let mut requested = Vec::new();
    for (folder, profile, names) in &plan.profiles {
        requested.extend(names.iter().map(|name| format!("{folder}/{name}")));
        if let Some(unbuilt) = build_profile(repo, dir, (profile, side), names, &plan.bins)? {
            return Ok(Err(unbuilt));
        }
    }
    let built = copied_builds(dir, &target, side)?;
    let unrecorded: Vec<&str> = requested
        .iter()
        .filter(|b| !built.contains_key(*b))
        .map(String::as_str)
        .collect();
    if unrecorded.is_empty() {
        return Ok(Ok(built));
    }
    Err(refused(format!(
        "falsify: {} built, but cargo wrote no dep-info under {} for {}, so what they were built \
         from is unknown and no test that runs one can be judged.",
        side.binaries(),
        target.display(),
        unrecorded.join(", ")
    )))
}

/// Writes the protocol's shadow in the worktree `dir`, as it holds `side`'s source, by
/// `SHADOW_STEP`.
///
/// # Errors
///
/// Why no test that reads the shadow can be judged: a cargo config outside the worktree, or the
/// step failed, with the end of what it said.
fn generate_shadow(repo: &Repo<'_>, dir: &Path, side: Whose) -> Result<(), Unjudged> {
    let doing = format!("generates {}", side.shadow());
    if let Some(refused) = cargo_config_refused(dir, &repo.env, &doing) {
        return Err(refused);
    }
    let args: Vec<&OsStr> = SHADOW_STEP.iter().map(OsStr::new).collect();
    let env = cargo_env(&repo.top, &repo.env);
    let ran = repo.logged(
        dir,
        &args,
        "falsify-shadow.log",
        CARGO_TIMEOUT_MS,
        &env,
        false,
    )?;
    if ran.ok {
        return Ok(());
    }
    Err(refused(format!(
        "falsify: `{}` failed in the temporary worktree, so it couldn't write {}, and no test \
         that reads {SHADOW} can be judged.\nThe end of what it said:\n{}",
        SHADOW_STEP.join(" "),
        side.shadow(),
        indented_tail(&ran.said)?
    )))
}

/// Installs the worktree's dependencies and runs their builds, offline first.
fn install(repo: &Repo<'_>, dir: &Path) -> Result<(), Unjudged> {
    let env = step_env(&repo.env);
    let pnpm = |args: &[&str], log: &str| -> Result<Option<String>, Unjudged> {
        let args: Vec<&OsStr> = std::iter::once(&"pnpm")
            .chain(args)
            .map(OsStr::new)
            .collect();
        let ran = repo.logged(dir, &args, log, INSTALL_TIMEOUT_MS, &env, false)?;
        if ran.ok {
            Ok(None)
        } else {
            indented_tail(&ran.said).map(Some).map_err(Unjudged::from)
        }
    };
    let mut said = Vec::new();
    for mode in INSTALL_MODES {
        // --ignore-scripts: the root `prepare` script would set core.hooksPath in the shared git
        // config; `pnpm rebuild` then runs the dependencies' builds allowBuilds approves.
        let log = format!("falsify-install{}.log", mode.get(1..).unwrap_or(mode));
        let args = ["install", "--frozen-lockfile", "--ignore-scripts", mode];
        let Some(failed) = pnpm(&args, &log)? else {
            return match pnpm(&["rebuild"], "falsify-rebuild.log")? {
                None => Ok(()),
                Some(unbuilt) => Err(refused(format!(
                    "falsify: `pnpm rebuild` couldn't run the dependencies' builds in the \
                     temporary worktree. A dependency with a build script has to be named in \
                     pnpm-workspace.yaml's allowBuilds, true to run it or false to leave it \
                     unbuilt.\n`pnpm rebuild` said:\n{unbuilt}"
                ))),
            };
        };
        said.push(format!("`pnpm install {mode}` said:\n{failed}"));
    }
    Err(refused(format!(
        "falsify: couldn't install dependencies in the temporary worktree; run `pnpm install` and \
         retry.\n{}",
        said.join("\n")
    )))
}

/// The projects each of `tests`' files runs in, as `vitest list` names them.
fn listed_projects(
    repo: &Repo<'_>,
    reader: &dyn Reader,
    dir: &Path,
    tests: &[&TestRef],
    (cap_ms, env): (u64, &Env),
) -> Result<Vec<(String, Vec<String>)>, Unjudged> {
    let list_file = dir.join("falsify-projects.json");
    let mut json_flag = OsString::from("--json=");
    json_flag.push(&list_file);
    let mut args: Vec<&OsStr> = ["pnpm", "exec", "vitest", "list", "--filesOnly"]
        .iter()
        .map(OsStr::new)
        .collect();
    args.push(&json_flag);
    let mut files: Vec<&str> = Vec::new();
    for t in tests {
        if !files.contains(&t.file.as_str()) {
            files.push(&t.file);
        }
    }
    args.extend(files.iter().map(OsStr::new));
    let listed = repo.logged(dir, &args, "falsify-vitest-list.log", cap_ms, env, false)?;
    let real = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned());
    let roots = [utf8(dir)?, utf8(&real)?];
    let listing = reader.listing(utf8(&list_file)?, &roots)?;
    if let Some(projects) = listing.projects {
        return Ok(projects);
    }
    // Listing only globs the config's include patterns, so a failure is a fault, not a verdict.
    let reason = if listed.ok && listing.written == Written::Json {
        "not a vitest file listing".to_owned()
    } else {
        no_output_reason(&listed.ended, &listing.written, "listing", cap_ms)
    };
    Err(refused(format!(
        "falsify: `vitest list` couldn't name the projects of the tests to judge ({reason}), so \
         none can be judged. The end of what it printed:\n{}",
        indented_tail(&listed.said)?
    )))
}

/// `path` as the text the reader takes; the temporary worktree's paths are falsify's own.
fn utf8(path: &Path) -> Result<&str, Unjudged> {
    path.to_str().ok_or_else(|| {
        refused(format!(
            "falsify: the path {} isn't UTF-8, so what vitest wrote there can't be read",
            path.display()
        ))
    })
}

/// The vitest runs of one worktree.
struct Runs<'a> {
    repo: &'a Repo<'a>,
    reader: &'a dyn Reader,
    dir: &'a Path,
    env: &'a Env,
    cap_ms: u64,
}

impl Runs<'_> {
    /// Runs each project's files, one run per project, as its own make target runs it, and
    /// gives what their reports say, and why each file whose run left no report has none. `tag`
    /// starts the names of the files a run leaves, and `on` follows `run` in what is said of it.
    fn run_projects(
        &self,
        runs: &[(String, Vec<String>)],
        tag: &str,
        on: &str,
    ) -> Result<(Report, BTreeMap<String, String>), Unjudged> {
        let mut report = Report::default();
        // What the reporter recorded of each run that left no report, read after every report so
        // a file another project's run judged in full keeps that run's verdict.
        let mut stopped = Report::default();
        let mut unreported = BTreeMap::new();
        for (index, (project, files)) in runs.iter().enumerate() {
            let counted_files = counted(files.len(), "file");
            say(&format!(
                "falsify: running the {project} project{on} ({counted_files})"
            ));
            let label = format!("{tag}{index}");
            let report_file = self.dir.join(format!("falsify-report-{label}.json"));
            let results_file = self.dir.join(format!("falsify-results-{label}.jsonl"));
            let ran = self.run(project, files, &label, on, &report_file, &results_file)?;
            let read = self
                .reader
                .report(utf8(&report_file)?, utf8(&results_file)?)?;
            if let Some(whole) = read.whole {
                report.extend(whole);
                continue;
            }
            // The run's tests that finished are judged from what the reporter recorded; each of
            // its targets that didn't is INVALID: say why once, and name it on each.
            let (recorded, written) = (read.recorded, read.written);
            let collected: Vec<&str> = recorded
                .suites
                .iter()
                .flat_map(|s| s.tests.iter().map(|a| a.status.as_str()))
                .collect();
            let finished = collected.iter().filter(|s| **s != UNFINISHED).count();
            let reason = no_output_reason(&ran.ended, &written, "report", self.cap_ms);
            let judged = if collected.is_empty() {
                String::new()
            } else {
                format!(
                    " {finished} of the {} tests it collected finished, and are judged from what \
                     falsify's reporter recorded as each ended.",
                    collected.len()
                )
            };
            say(&format!(
                "falsify: the {project} run{on} ({counted_files}) left no report: {reason}.{judged} The \
                 end of what it printed:\n{}",
                indented_tail(&ran.said)?
            ));
            stopped.extend(recorded);
            for file in files {
                unreported.insert(file.clone(), format!("the {project} run{on}: {reason}"));
            }
        }
        report.extend(stopped);
        Ok((report, unreported))
    }

    /// One project's run, with falsify's reporter beside vitest's JSON report, each placing every
    /// result on the line of the call that made it (`includeTaskLocation`), which is how a test's
    /// cases are told from another's.
    fn run(
        &self,
        project: &str,
        files: &[String],
        label: &str,
        on: &str,
        report_file: &Path,
        results_file: &Path,
    ) -> Result<Logged, Unjudged> {
        let mut reporter = OsString::from("--reporter=");
        reporter.push(self.repo.rail_root.join("scripts/falsify-reporter.ts"));
        let mut output = OsString::from("--outputFile=");
        output.push(report_file);
        let words = ["pnpm", "exec", "vitest", "run", "--project", project];
        let mut args: Vec<&OsStr> = words.iter().map(OsStr::new).collect();
        args.extend(files.iter().map(OsStr::new));
        args.extend([
            reporter.as_os_str(),
            OsStr::new("--reporter=json"),
            output.as_os_str(),
            OsStr::new("--includeTaskLocation"),
        ]);
        let mut env = self.env.clone();
        env.insert(RESULTS_FILE_ENV.into(), results_file.as_os_str().to_owned());
        let start = Instant::now();
        let ran = self.repo.logged(
            self.dir,
            &args,
            &format!("falsify-vitest-{label}.log"),
            self.cap_ms,
            &env,
            true,
        )?;
        let ms = start.elapsed().as_millis();
        say(&format!(
            "falsify: the {project} run{on} took {} s",
            (ms + 500) / 1000
        ));
        Ok(ran)
    }
}

/// Workspace package names mapped to their folders, read from `apps/*` and `packages/*` under
/// `top`.
fn workspace_packages(top: &Path) -> BTreeMap<String, String> {
    let mut packages = BTreeMap::new();
    for group in ["apps", "packages"] {
        let Ok(entries) = fs::read_dir(top.join(group)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(text) = fs::read_to_string(entry.path().join("package.json")) else {
                continue;
            };
            let parsed: Option<serde_json::Value> = serde_json::from_str(&text).ok();
            if let Some(package) = parsed
                .as_ref()
                .and_then(|p| p.get("name"))
                .and_then(serde_json::Value::as_str)
            {
                packages.insert(package.to_owned(), format!("{group}/{name}"));
            }
        }
    }
    packages
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::BadPattern;

    #[test]
    fn takes_no_arguments_or_a_base_and_refuses_anything_else() {
        let args = |list: &[&str]| -> Vec<OsString> { list.iter().map(OsString::from).collect() };
        let base = |b: Option<&str>| Judging {
            base: b.map(str::to_owned),
            ..Judging::default()
        };
        assert_eq!(
            [
                judge_args(&args(&[])),
                judge_args(&args(&["--base", "origin/x"])),
                judge_args(&args(&["--base", "-x"])),
                judge_args(&args(&["--base"])),
                judge_args(&args(&["--base", "a", "b"])),
            ],
            [
                Ok(base(None)),
                Ok(base(Some("origin/x"))),
                Err(USAGE.to_owned()),
                Err(USAGE.to_owned()),
                Err(USAGE.to_owned()),
            ]
        );
    }

    #[test]
    fn takes_a_shard_beside_the_base_once_each_in_either_order() {
        let args = |list: &[&str]| -> Vec<OsString> { list.iter().map(OsString::from).collect() };
        let judging = |base: Option<&str>, shard: &str| Judging {
            base: base.map(str::to_owned),
            shard: Shard::parse(shard),
            ledger: None,
        };
        assert_eq!(
            judge_args(&args(&["--base", "origin/x", "--shard", "2/3"])),
            Ok(judging(Some("origin/x"), "2/3"))
        );
        assert_eq!(
            judge_args(&args(&["--shard", "1/3", "--base", "b"])),
            Ok(judging(Some("b"), "1/3"))
        );
        assert_eq!(
            judge_args(&args(&["--shard", "3/3"])),
            Ok(judging(None, "3/3"))
        );
        for bad in [
            &["--shard", "4/3"][..],
            &["--shard"],
            &["--shard", "1/3", "--shard", "2/3"],
            &["--base", "a", "--base", "b"],
            &["--shard", "1/3", "x"],
        ] {
            assert_eq!(judge_args(&args(bad)), Err(USAGE.to_owned()), "{bad:?}");
        }
    }

    #[test]
    fn takes_a_ledger_only_beside_a_shard_and_only_once() {
        let args = |list: &[&str]| -> Vec<OsString> { list.iter().map(OsString::from).collect() };
        assert_eq!(
            judge_args(&args(&["--ledger", "out", "--shard", "2/3"])),
            Ok(Judging {
                base: None,
                shard: Shard::parse("2/3"),
                ledger: Some(PathBuf::from("out")),
            })
        );
        for bad in [
            &["--ledger", "out"][..],
            &["--base", "b", "--ledger", "out"],
            &["--shard", "1/3", "--ledger"],
            &["--shard", "1/3", "--ledger", "a", "--ledger", "b"],
        ] {
            assert_eq!(judge_args(&args(bad)), Err(USAGE.to_owned()), "{bad:?}");
        }
    }

    #[test]
    fn gives_the_last_printable_lines_of_what_a_command_said_indented() -> Result<(), BadPattern> {
        let many = (1..=25).fold(String::new(), |all, n| all + &format!("line {n}  \n\n"));
        assert_eq!(
            [
                indented_tail("")?,
                indented_tail("\x1b[31mred\x1b[0m\r\n \n")?,
                indented_tail(&many)?
                    .lines()
                    .map(str::to_owned)
                    .take(1)
                    .collect(),
                indented_tail(&many)?.lines().count().to_string(),
            ],
            ["  (nothing)", "  red", "  line 6", "20"]
        );
        Ok(())
    }

    #[test]
    fn takes_a_run_as_timed_out_only_when_capped_says_it_stopped_it_at_its_time_cap() {
        assert_eq!(
            [
                "x\ncapped: peak 1.0 GiB of 8.0 GiB\ncapped: stopped at the 5 min time cap\n",
                "capped: under the enclosing run's 8.0 GiB memory cap\n\
                 capped: stopped at the 5 min time cap",
                "capped: peak 1.0 GiB of 8.0 GiB\ncapped: stopped the run at the 8.0 GiB memory cap",
                // A test printing capped's line, and capped saying nothing of a cap.
                "capped: stopped at the 5 min time cap\ncapped: peak 1.0 GiB of 8.0 GiB\n",
                "capped: stopped at the 5 min time cap\n",
            ]
            .map(hit_time_cap),
            [true, true, false, false, false]
        );
    }

    #[test]
    fn names_the_memory_cap_that_ended_a_build_rather_than_what_cargo_said() {
        let ran = |memory_cap: Option<&str>| Cargo {
            ok: false,
            timed_out: false,
            memory_cap: memory_cap.map(str::to_owned),
            out: String::new(),
            said: "error: could not compile `bazhen` (bin \"bazhen\")".to_owned(),
        };
        assert_eq!(
            [
                build_failure(&ran(Some(
                    "capped: stopped the run at the 8.0 GiB memory cap"
                ))),
                build_failure(&ran(None)),
            ],
            [
                "its memory cap ended it (capped: stopped the run at the 8.0 GiB memory cap)"
                    .to_owned(),
                "cargo said:\n  error: could not compile `bazhen` (bin \"bazhen\")".to_owned(),
            ]
        );
    }

    #[test]
    fn says_the_errors_cargo_named_made_printable() {
        let said =
            "error: x\r::error::forged ##[error]y\u{202e}z\nerror[E0425]: \u{1b}[1mw\u{1b}[0m";
        let ran = Cargo {
            ok: false,
            timed_out: false,
            memory_cap: None,
            out: String::new(),
            said: said.to_owned(),
        };
        assert_eq!(
            [build_cause(&ran), build_failure(&ran)],
            [
                "cargo said: error: x ::error::forged #\\#[error]y z, and 1 more".to_owned(),
                "cargo said:\n  error: x ::error::forged #\\#[error]y z\n  error[E0425]: w"
                    .to_owned()
            ]
        );
    }

    #[test]
    fn says_in_one_line_why_a_build_failed_its_cap_or_the_first_error_cargo_named() {
        let ran = |timed_out: bool, memory_cap: Option<&str>, said: &str| Cargo {
            ok: false,
            timed_out,
            memory_cap: memory_cap.map(str::to_owned),
            out: String::new(),
            said: said.to_owned(),
        };
        let two = "error[E0425]: cannot find value `x` in this scope\n  context\n\
                   error: could not compile `bazhen` (bin \"bazhen\")";
        let cap = "capped: stopped the run at the 8.0 GiB memory cap";
        assert_eq!(
            [
                build_cause(&ran(false, None, two)),
                build_cause(&ran(false, None, "error: could not compile `bazhen`")),
                build_cause(&ran(true, None, two)),
                build_cause(&ran(false, Some(cap), two)),
                build_cause(&ran(false, None, "warning: unused")),
            ],
            [
                "cargo said: error[E0425]: cannot find value `x` in this scope, and 1 more"
                    .to_owned(),
                "cargo said: error: could not compile `bazhen`".to_owned(),
                format!("it timed out after {} s", CARGO_TIMEOUT_MS / 1000),
                format!("its memory cap ended it ({cap})"),
                "it named no cargo error".to_owned(),
            ]
        );
    }

    #[test]
    fn names_the_memory_cap_only_from_capped_s_own_report_of_a_kill() {
        let report = |lines: &[&str]| lines.join("\n");
        assert_eq!(
            [
                report(&[
                    "x",
                    "capped: peak 8.0 GiB of 8.0 GiB",
                    "capped: stopped the run at the 8.0 GiB memory cap"
                ]),
                report(&[
                    "capped: under the enclosing run's 8.0 GiB memory cap",
                    "capped: killed 1 process(es) in the enclosing run while it ran, at its 8.0 \
                     GiB memory cap"
                ]),
                report(&["capped: under the enclosing run's 8.0 GiB memory cap"]),
                report(&[
                    "capped: killed 1 process(es) at the 8.0 GiB memory cap",
                    "capped: peak 1.0 GiB of 8.0 GiB"
                ]),
            ]
            .map(|said| memory_cap(&said)),
            [
                Some("capped: stopped the run at the 8.0 GiB memory cap".to_owned()),
                Some(
                    "capped: killed 1 process(es) in the enclosing run while it ran, at its 8.0 \
                     GiB memory cap"
                        .to_owned()
                ),
                None,
                None,
            ]
        );
    }
    #[test]
    fn keeps_of_what_a_step_said_only_its_command_s_lines_not_capped_s_note_or_report() {
        let said = |lines: &[&str]| lines.join("\n");
        let note = "capped: systemd-run is missing, so a watchdog checks memory instead";
        assert_eq!(
            [
                said(&[
                    note,
                    "a",
                    "capped: b",
                    "capped: peak 0 MiB of 8.0 GiB",
                    "capped: stopped at the 1 s time cap",
                ]),
                said(&[
                    "a",
                    note,
                    "capped: under the enclosing run's 8.0 GiB memory cap"
                ]),
                said(&[note, "capped: peak 1 MiB of 8.0 GiB"]),
                said(&["a", "b"]),
            ]
            .map(|text| command_said(&text)),
            [
                said(&["a", "capped: b"]),
                said(&["a", note]),
                String::new(),
                said(&["a", "b"]),
            ]
        );
    }

    /// A folder of a case's own, removed when the case ends.
    struct Scratch {
        dir: PathBuf,
        removed: bool,
    }

    impl Scratch {
        /// `dir`, emptied of what an earlier run left.
        fn new(dir: PathBuf) -> Result<Self, Unjudged> {
            match fs::remove_dir_all(&dir) {
                Err(why) if why.kind() != io::ErrorKind::NotFound => return Err(why.into()),
                _ => {}
            }
            fs::create_dir_all(&dir)?;
            Ok(Self {
                dir,
                removed: false,
            })
        }

        /// Removes the folder, saying why it couldn't.
        fn remove(mut self) -> Result<(), Unjudged> {
            self.removed = true;
            Ok(fs::remove_dir_all(&self.dir)?)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // Reached only when the case already failed, whose error is the one to report.
            if !self.removed {
                let _ = fs::remove_dir_all(&self.dir);
            }
        }
    }

    /// A repository of its own whose main holds a TypeScript source and a crate's source, with a
    /// branch, `work`, that `change` makes from git commands run in it; then whether falsify
    /// judges Rust on that branch against main.
    fn judges_rust_after(name: &str, change: &[&[&str]]) -> Result<Option<bool>, Unjudged> {
        let scratch = Scratch::new(
            std::env::temp_dir().join(format!("falsify-judges-rust-{name}-{}", std::process::id())),
        )?;
        let dir = &scratch.dir;
        fs::create_dir_all(dir.join("packages/a/src"))?;
        fs::create_dir_all(dir.join("crates/x/src"))?;
        fs::write(dir.join("packages/a/src/x.ts"), "export const a = 1;\n")?;
        fs::write(
            dir.join("crates/x/src/lib.rs"),
            "pub fn x() -> u8 {\n    1\n}\n",
        )?;
        let mut env: Env = ["PATH", "HOME"]
            .iter()
            .filter_map(|k| Some((OsString::from(k), std::env::var_os(k)?)))
            .collect();
        env.insert("GIT_CONFIG_GLOBAL".into(), "/dev/null".into());
        env.insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
        let setup: [&[&str]; 6] = [
            &["init", "--quiet", "--initial-branch=main"],
            &["config", "user.name", "Falsify Test"],
            &["config", "user.email", "falsify@example.com"],
            &["add", "."],
            &["commit", "--quiet", "-m", "base"],
            &["checkout", "--quiet", "-b", "work"],
        ];
        for args in setup.iter().chain(change) {
            git(args, dir, &env)?;
        }
        let judged = judges_rust(dir, &env, "main")?;
        scratch.remove()?;
        Ok(judged)
    }

    #[test]
    fn judges_no_rust_on_a_branch_that_changes_only_typescript() -> Result<(), Unjudged> {
        let judged = judges_rust_after(
            "typescript",
            &[
                &["rm", "--quiet", "packages/a/src/x.ts"],
                &["commit", "--quiet", "-m", "typescript"],
            ],
        )?;
        assert_eq!(judged, Some(false));
        Ok(())
    }

    #[test]
    fn judges_rust_on_a_branch_that_changes_a_crate() -> Result<(), Unjudged> {
        let judged = judges_rust_after(
            "crate",
            &[
                &["rm", "--quiet", "crates/x/src/lib.rs"],
                &["commit", "--quiet", "-m", "crate"],
            ],
        )?;
        assert_eq!(judged, Some(true));
        Ok(())
    }

    #[test]
    fn judges_rust_on_a_branch_that_renames_a_crate_s_file_out_of_crates() -> Result<(), Unjudged> {
        let judged = judges_rust_after(
            "rename",
            &[
                &["mv", "crates/x/src/lib.rs", "packages/a/src/lib.rs"],
                &["commit", "--quiet", "-m", "rename"],
            ],
        )?;
        assert_eq!(judged, Some(true));
        Ok(())
    }
}
