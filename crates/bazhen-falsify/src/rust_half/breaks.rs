//! A new Rust test's controls: a commit on the branch whose message holds a ```` ```diff ```` block
//! breaking code the test's crate compiles outside its tests, and a `Control:` line naming the test
//! by its full path. Each break is checked before any test runs, then applied in the worktree at
//! HEAD after the unmutated run and before any mutant: the test must fail under it twice on an
//! assertion of its own, and pass again once it is undone.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::Limits;
use super::{
    LIST_TIME, RUN_MEMORY, Ran, Runner, TEST_BUILD, Unjudged, counted, git, passing, say, span,
};
use crate::binaries::dep_info_sources;
use crate::build_scope::Scope;
use crate::controls::holds_path;
use crate::guards::{Break, numstat_paths, reshapes};
use crate::mutants::{Unmutate, hunks, unmutate};
use crate::nextest::{RustTest, TestEvent, nextest_filter, packages_of, test_events};
use crate::rust_source::{Gate, cfg_test_spans, gated_module_files, literals, rust_code};
use crate::shard::{Shard, assign};
use crate::test_code::{TestCode, failed_on_assertion};

/// The most commits carrying a Rust control's break that falsify runs: each runs its tests up to
/// three times.
pub(super) const MAX_RUST_CONTROL_BREAKS: usize = 20;

/// A commit whose `Control:` lines name new Rust tests: its break, and the tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RustBreak {
    pub(super) commit: String,
    /// Every fenced block of its message, as one patch; empty when it has none.
    pub(super) patch: String,
    pub(super) tests: Vec<RustTest>,
}

impl RustBreak {
    /// The commit as falsify names it.
    #[must_use]
    pub(super) fn short(&self) -> &str {
        self.commit.get(..12).unwrap_or(&self.commit)
    }
}

/// The Rust controls among `breaks`: each commit with no `Guard:` line whose `Control:` lines name
/// tests of `added` by their full paths, with those tests.
#[must_use]
pub(super) fn rust_breaks(breaks: &[Break], added: &[RustTest]) -> Vec<RustBreak> {
    breaks
        .iter()
        .filter(|b| b.guards.is_empty())
        .filter_map(|b| {
            let tests: Vec<RustTest> = added
                .iter()
                .filter(|t| b.controls.iter().any(|s| holds_path(s, &t.path)))
                .cloned()
                .collect();
            (!tests.is_empty()).then(|| RustBreak {
                commit: b.commit.clone(),
                patch: b.patch.clone(),
                tests,
            })
        })
        .collect()
}

/// The new tests `shard` judges, of `added`, the breaks that judge them, and the new tests
/// another shard judges (`crate::shard`).
pub(super) fn of_shard(
    shard: Shard,
    added: Vec<RustTest>,
    breaks: Vec<RustBreak>,
) -> (Vec<RustTest>, Vec<RustBreak>, Vec<RustTest>) {
    let keys: Vec<String> = added.iter().map(RustTest::key).collect();
    let judged: Vec<BTreeSet<String>> = breaks
        .iter()
        .map(|b| b.tests.iter().map(RustTest::key).collect())
        .collect();
    let shard_of = assign(&keys, &judged, shard.count);
    let ours = |t: &RustTest| shard_of.get(&t.key()) == Some(&shard.index);
    let (here, elsewhere) = added.into_iter().partition(&ours);
    let breaks = breaks
        .into_iter()
        .filter(|b| b.tests.iter().any(&ours))
        .collect();
    (here, breaks, elsewhere)
}

/// Why falsify refuses the branch's Rust controls before anything runs, if it does: more commits
/// carry a break than it runs.
#[must_use]
pub(super) fn too_many(breaks: &[RustBreak]) -> Option<String> {
    let n = breaks.iter().filter(|b| !b.patch.is_empty()).count();
    (n > MAX_RUST_CONTROL_BREAKS).then(|| {
        format!(
            "falsify: {n} commits carry a Rust control's break, and falsify runs at most \
             {MAX_RUST_CONTROL_BREAKS}. Give the controls of Rust tests that break the same code \
             one commit."
        )
    })
}

/// For each artifact a `cargo build --message-format json` run reports, a build script's aside,
/// the files its dep-info may be, any one of which is it: each file it wrote with `.d` for its
/// extension, and that less a `lib` prefix, as cargo names a library's.
#[must_use]
pub(super) fn dep_info_files(output: &str) -> Vec<Vec<PathBuf>> {
    output
        .split('\n')
        .filter(|line| line.starts_with('{'))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|m| m.get("reason").and_then(Value::as_str) == Some("compiler-artifact"))
        .filter(|m| {
            !m.pointer("/target/kind")
                .and_then(Value::as_array)
                .is_some_and(|kinds| kinds.iter().any(|k| k == "custom-build"))
        })
        .map(|m| {
            let wrote = m
                .get("filenames")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .chain(m.get("executable"))
                .filter_map(Value::as_str);
            let mut candidates: Vec<PathBuf> = Vec::new();
            for file in wrote {
                let path = PathBuf::from(file);
                let mut each = vec![path.with_extension("d")];
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                    && let Some(bare) = stem.strip_prefix("lib")
                {
                    each.push(path.with_file_name(format!("{bare}.d")));
                }
                for candidate in each {
                    if !candidates.contains(&candidate) {
                        candidates.push(candidate);
                    }
                }
            }
            candidates
        })
        .collect()
}

/// Each crate's features only a dev-dependency turns on, by the folder its manifest is in under
/// `root`, as `crates/x/`: those a dev-dependency on it asks for, less those a normal or build
/// dependency on it asks for, and its default.
#[must_use]
pub(super) fn dev_only_features(metadata: &Value, root: &str) -> BTreeMap<String, Vec<String>> {
    let packages: &[Value] = metadata
        .get("packages")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice);
    let mut asked: BTreeMap<(&str, bool), BTreeSet<&str>> = BTreeMap::new();
    for dep in packages
        .iter()
        .filter_map(|p| p.get("dependencies").and_then(Value::as_array))
        .flatten()
    {
        let Some(name) = dep.get("name").and_then(Value::as_str) else {
            continue;
        };
        let dev = dep.get("kind").and_then(Value::as_str) == Some("dev");
        let features = dep
            .get("features")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str);
        asked.entry((name, dev)).or_default().extend(features);
    }
    let prefix = format!("{root}/");
    let mut out = BTreeMap::new();
    for package in packages {
        let (Some(name), Some(manifest)) = (
            package.get("name").and_then(Value::as_str),
            package.get("manifest_path").and_then(Value::as_str),
        ) else {
            continue;
        };
        let Some(dir) = manifest
            .strip_prefix(&prefix)
            .and_then(|m| m.strip_suffix("Cargo.toml"))
        else {
            continue;
        };
        let default: BTreeSet<&str> = package
            .pointer("/features/default")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let product = asked.get(&(name, false));
        let only: Vec<String> = asked
            .get(&(name, true))
            .into_iter()
            .flatten()
            .filter(|f| !default.contains(*f) && !product.is_some_and(|p| p.contains(*f)))
            .map(|f| (*f).to_owned())
            .collect();
        if !only.is_empty() {
            out.insert(dir.to_owned(), only);
        }
    }
    out
}

/// Whether `line`, counted from 1, is in one of `spans`.
fn within(spans: &[(usize, usize)], line: i64) -> bool {
    usize::try_from(line).is_ok_and(|l| spans.iter().any(|(from, to)| (*from..=*to).contains(&l)))
}

/// Where a break of `path`, which makes `head` into `broken` as `diff` (at no context) says,
/// changes code compiled only for tests (`cfg_test_spans`), as the reason it may not: it changes
/// or removes a line of such code at HEAD, writes one that is such code in the broken text, or
/// inserts a line inside such code at HEAD.
#[must_use]
pub(super) fn changes_test_code(
    path: &str,
    (head, broken): (&str, &str),
    diff: &str,
    dev_features: &[String],
) -> Option<String> {
    let before = cfg_test_spans(head, dev_features);
    let after = cfg_test_spans(broken, dev_features);
    for h in hunks(diff) {
        if let Some(line) = (h.old_start..h.old_start + h.old_count).find(|l| within(&before, *l)) {
            return Some(format!(
                "changes line {line} of {path}, which compiles only for tests"
            ));
        }
        if let Some(line) = (h.new_start..h.new_start + h.new_count).find(|l| within(&after, *l)) {
            return Some(format!(
                "writes line {line} of {path} as it breaks it, which compiles only for tests"
            ));
        }
        let inside = before
            .iter()
            .any(|(from, to)| (*from..*to).contains(&usize::try_from(h.old_start).unwrap_or(0)));
        if h.old_count == 0 && inside {
            return Some(format!(
                "inserts a line after line {} of {path}, inside code that compiles only for tests",
                h.old_start
            ));
        }
    }
    None
}

/// Where a break of `path`, which makes `head` into `broken` as `diff` (at no context) says, adds a
/// `#[track_caller]`, in a `cfg_attr` or not, as the reason it may not: a panic in a function
/// marked so names its caller's line, which may be the test's own, so a test that asserts nothing
/// would read as failing on its assertion. A hunk adds one when its lines as the break writes them
/// name `track_caller` in code more often than the lines it replaces.
#[must_use]
pub(super) fn adds_track_caller(
    path: &str,
    (head, broken): (&str, &str),
    diff: &str,
) -> Option<String> {
    let count = |text: &str, from: i64, count: i64| -> usize {
        let code = rust_code(text);
        let lines: Vec<&str> = code.lines().collect();
        (from..from + count)
            .filter_map(|l| usize::try_from(l - 1).ok().and_then(|l| lines.get(l)))
            .map(|line| {
                let words = line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
                words.filter(|w| *w == "track_caller").count()
            })
            .sum()
    };
    let added = hunks(diff).into_iter().find(|h| {
        count(broken, h.new_start, h.new_count) > count(head, h.old_start, h.old_count)
    })?;
    Some(format!(
        "adds a #[track_caller] at line {} of {path}, which would have a panic in that function \
         name its caller's line, the test's own among them",
        added.new_start
    ))
}

/// A break checked before any run: the files it changes, each with its diff against HEAD at no
/// context, and why it can't run for each test it names that it can't, by the test's key.
#[derive(Debug)]
pub(super) struct Checked<'a> {
    pub(super) brk: &'a RustBreak,
    diffs: Vec<(String, String)>,
    pub(super) refused: BTreeMap<String, String>,
}

impl Checked<'_> {
    fn refuse_all(&mut self, tests: &[&RustTest], why: &str) {
        for t in tests {
            self.refused
                .entry(t.key())
                .or_insert_with(|| why.to_owned());
        }
    }
}

/// What a test's controls came to, by its key: the breaks that held for it, and why one didn't,
/// the first reason given.
#[derive(Debug, Default)]
pub(super) struct Held {
    pub(super) held: BTreeMap<String, Vec<String>>,
    pub(super) unheld: BTreeMap<String, String>,
}

impl Held {
    /// What the checks refused, before any run.
    pub(super) fn of(checked: &[Checked<'_>]) -> Self {
        let mut held = Self::default();
        for c in checked {
            for (test, why) in &c.refused {
                held.unheld
                    .entry(test.clone())
                    .or_insert_with(|| why.clone());
            }
        }
        held
    }
}

/// `text` without whitespace.
fn bare(text: &str) -> String {
    text.split_whitespace().collect()
}

/// Whether `before` and `after`, a file's text, differ in code: in Rust, comments and layout
/// aside, a literal's text counting; else, whitespace aside.
fn code_differs(path: &str, before: &str, after: &str) -> bool {
    if is_rust(path) {
        bare(&rust_code(before)) != bare(&rust_code(after)) || literals(before) != literals(after)
    } else {
        bare(before) != bare(after)
    }
}

impl Runner {
    /// The files of the worktree, by their paths in it, that `cargo build -p <package>`, with the
    /// test build's options but its tests, compiles: what the dep-info of each artifact it reports
    /// names, a build script's aside. Or why they can't be told.
    fn compiled(
        &self,
        package: &str,
        root: &str,
    ) -> Result<Result<BTreeSet<String>, String>, Unjudged> {
        let mut command = self.capped();
        command.args(["--memory", RUN_MEMORY, "--time", LIST_TIME, "--"]);
        command.args(["cargo", "build", "-p", package]);
        command.args(TEST_BUILD);
        command.args(["--message-format", "json"]);
        let (ok, out, _) = self.capture(command, self.rust_env(), "falsify-build.json", None)?;
        if !ok {
            return Ok(Err(format!(
                "`cargo build -p {package}` failed, so what it compiles is unknown"
            )));
        }
        let mut files = BTreeSet::new();
        for candidates in dep_info_files(&out) {
            let Some(text) = candidates.iter().find_map(|p| fs::read_to_string(p).ok()) else {
                return Ok(Err(format!(
                    "`cargo build -p {package}` left no dep-info for an artifact, so what it \
                     compiles is unknown"
                )));
            };
            files.extend(dep_info_sources(&text, root));
        }
        Ok(Ok(files))
    }

    /// `git <args>` in the worktree: what it printed, or `None` when it failed.
    fn git_if(&self, args: &[&str]) -> Result<Option<String>, Unjudged> {
        match git(args, &self.dir, &self.env) {
            Ok(out) => Ok(Some(out)),
            Err(Unjudged::Refused(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Applies the break `patch`, which changes `paths`, runs `body`, and undoes the break,
    /// whatever happened, proving each file as it was.
    fn with_break<T>(
        &self,
        (short, patch, paths): (&str, &str, &[String]),
        body: impl FnOnce() -> Result<T, Unjudged>,
    ) -> Result<T, Unjudged> {
        let mut originals = Vec::new();
        for path in paths {
            originals.push(fs::read(self.dir.join(path))?);
        }
        let patch_file = self.dir.join("falsify-break.patch");
        fs::write(&patch_file, patch)?;
        let file = patch_file.to_string_lossy().into_owned();
        let ran = match self.git_if(&["apply", "--recount", &file])? {
            Some(_) => body(),
            None => Err(Unjudged::Refused(format!(
                "falsify: couldn't apply the break in {short}"
            ))),
        };
        let mut undo = vec!["checkout", "--quiet", "--"];
        undo.extend(paths.iter().map(String::as_str));
        let undone = git(&undo, &self.dir, &self.env);
        let out = ran?;
        undone?;
        for (path, original) in paths.iter().zip(&originals) {
            if fs::read(self.dir.join(path))? != *original {
                return Err(Unjudged::Refused(format!(
                    "falsify: couldn't undo the break in {short}"
                )));
            }
        }
        Ok(out)
    }
}

/// Whether `path` names a Rust source file.
fn is_rust(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .is_some_and(|e| e == "rs")
}

/// The files `patch` modifies, as `git apply` reads it in the worktree without applying it, or
/// why it may not be a break: it doesn't read as a patch, or it does more than modify text.
fn break_paths(runner: &Runner, patch: &str) -> Result<Result<Vec<String>, String>, Unjudged> {
    let patch_file = runner.dir.join("falsify-break.patch");
    fs::write(&patch_file, patch)?;
    let file = patch_file.to_string_lossy().into_owned();
    let read = |flags: &[&str]| {
        let mut args = vec!["apply", "--recount"];
        args.extend(flags);
        args.push(&file);
        runner.git_if(&args)
    };
    let (Some(numstat), Some(summary)) = (read(&["--numstat", "-z"])?, read(&["--summary"])?)
    else {
        return Ok(Err("doesn't read as a patch".to_owned()));
    };
    if read(&["--check"])?.is_none() {
        return Ok(Err(
            "doesn't apply to HEAD. If git's message cleanup collapsed its blank \
                       lines, commit it with --cleanup=verbatim"
                .to_owned(),
        ));
    }
    Ok(match numstat_paths(&numstat) {
        Some(paths) if !reshapes(&summary) => Ok(paths),
        _ => Err(
            "must only modify text: it may not create, delete, rename or copy a file, change \
                  a mode, or be binary"
                .to_owned(),
        ),
    })
}

/// Why a break may not change `path` for a test of `package`, whose non-test build compiles
/// `compiled`, if it may not: it is a build script, a module `gated` compiles only under tests or
/// a dev-only feature, or other than what that build compiles.
fn unbuilt_refusal(
    path: &str,
    package: &str,
    gated: &BTreeMap<String, Gate>,
    compiled: &Result<BTreeSet<String>, String>,
) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    Some(if name == "build.rs" {
        format!("{path} is a build script")
    } else if let Some(gate) = gated.get(path) {
        match gate {
            Gate::Test => format!("{path} is a test module, compiled only for tests"),
            Gate::DevFeature(f) => {
                format!("{path} is a module compiled only under the dev-only feature `{f}`")
            }
        }
    } else {
        match compiled {
            Ok(files) if files.contains(path) => return None,
            Err(why) => why.clone(),
            Ok(_) => format!(
                "{path} isn't code `cargo build -p {package}` compiles, which leaves out tests and \
                 what only they use"
            ),
        }
    })
}

/// What the check of each break reads once: the worktree's root, cargo's metadata, what each
/// crate's non-test build compiles, and the module files compiled only under a gate.
struct Known<'a> {
    root: String,
    sources: &'a BTreeMap<String, String>,
    metadata: Option<Result<Value, String>>,
    compiled: BTreeMap<String, Result<BTreeSet<String>, String>>,
    gated: Option<BTreeMap<String, Gate>>,
}

impl Known<'_> {
    /// What `package`'s non-test build compiles, built the first time it is asked.
    fn compiled(
        &mut self,
        runner: &Runner,
        package: &str,
    ) -> Result<Result<BTreeSet<String>, String>, Unjudged> {
        if let Some(files) = self.compiled.get(package) {
            return Ok(files.clone());
        }
        let files = runner.compiled(package, &self.root)?;
        self.compiled.insert(package.to_owned(), files.clone());
        Ok(files)
    }

    /// The module files of the branch compiled only under tests or a dev-only feature of their
    /// crate (`gated_module_files`), found the first time it is asked. With no metadata, only
    /// those under tests: a Rust file's break is refused anyway when its dev-only features can't
    /// be told.
    fn gated(&mut self, runner: &Runner) -> Result<BTreeMap<String, Gate>, Unjudged> {
        if let Some(gated) = &self.gated {
            return Ok(gated.clone());
        }
        if self.metadata.is_none() {
            self.metadata = Some(runner.metadata()?);
        }
        let by_dir = match &self.metadata {
            Some(Ok(metadata)) => dev_only_features(metadata, &self.root),
            _ => BTreeMap::new(),
        };
        let dev = |file: &str| -> Vec<String> {
            by_dir
                .iter()
                .filter(|(dir, _)| file.starts_with(dir.as_str()))
                .flat_map(|(_, features)| features.iter().cloned())
                .collect()
        };
        let gated = gated_module_files(self.sources, &dev);
        self.gated = Some(gated.clone());
        Ok(gated)
    }

    /// The dev-only features of the crate `path` is in, read from cargo's metadata the first time
    /// it is asked, or why they can't be told.
    fn dev_features(
        &mut self,
        runner: &Runner,
        path: &str,
    ) -> Result<Result<Vec<String>, String>, Unjudged> {
        if self.metadata.is_none() {
            self.metadata = Some(runner.metadata()?);
        }
        Ok(match &self.metadata {
            Some(Ok(metadata)) => Ok(dev_only_features(metadata, &self.root)
                .into_iter()
                .filter(|(dir, _)| path.starts_with(dir.as_str()))
                .flat_map(|(_, features)| features)
                .collect()),
            Some(Err(why)) => Err(why.clone()),
            None => Ok(Vec::new()),
        })
    }
}

/// Each of `paths` as the break `patch` leaves it, with its diff against HEAD at no context, or
/// why the break may not run: it adds a `#[track_caller]`, changes code compiled only for tests,
/// or changes no code at all.
fn broken_texts(
    runner: &Runner,
    known: &mut Known<'_>,
    (short, patch, paths): (&str, &str, &[String]),
) -> Result<Result<Vec<(String, String)>, String>, Unjudged> {
    let mut heads = Vec::new();
    for path in paths {
        heads.push(fs::read_to_string(runner.dir.join(path))?);
    }
    let broken = runner.with_break((short, patch, paths), || {
        let mut each = Vec::new();
        for path in paths {
            let text = fs::read_to_string(runner.dir.join(path))?;
            let diff = git(
                &["diff", "-U0", "--no-color", "--no-ext-diff", "--", path],
                &runner.dir,
                &runner.env,
            )?;
            each.push((text, diff));
        }
        Ok(each)
    })?;
    for ((path, head), (text, diff)) in paths.iter().zip(&heads).zip(&broken) {
        if !is_rust(path) {
            continue;
        }
        if let Some(why) = adds_track_caller(path, (head, text), diff) {
            return Ok(Err(why));
        }
        let features = match known.dev_features(runner, path)? {
            Ok(features) => features,
            Err(why) => return Ok(Err(format!("can't be checked: {why}"))),
        };
        if let Some(why) = changes_test_code(path, (head, text), diff, &features) {
            return Ok(Err(why));
        }
    }
    let changed = paths
        .iter()
        .zip(&heads)
        .zip(&broken)
        .any(|((path, head), (text, _))| code_differs(path, head, text));
    if !changed {
        return Ok(Err("changes no code, only comments or layout".to_owned()));
    }
    Ok(Ok(paths
        .iter()
        .zip(broken)
        .map(|(path, (_, diff))| (path.clone(), diff))
        .collect()))
}

/// Checks each break before any test runs, for the tests of `runnable` it names: it must hold a
/// patch that only modifies text and applies to HEAD, of files `cargo build -p` of each test's
/// crate compiles, never a build script or a test module, change code, add no `#[track_caller]`
/// (`adds_track_caller`), and change no code compiled only for tests (`changes_test_code`).
pub(super) fn check<'a>(
    runner: &Runner,
    report: &Value,
    sources: &BTreeMap<String, String>,
    breaks: &'a [RustBreak],
    runnable: &BTreeSet<String>,
) -> Result<Vec<Checked<'a>>, Unjudged> {
    let mut known = Known {
        root: runner.dir.canonicalize()?.to_string_lossy().into_owned(),
        sources,
        metadata: None,
        compiled: BTreeMap::new(),
        gated: None,
    };
    let mut out = Vec::new();
    for brk in breaks {
        let short = brk.short();
        let mut c = Checked {
            brk,
            diffs: Vec::new(),
            refused: BTreeMap::new(),
        };
        let tests: Vec<&RustTest> = brk
            .tests
            .iter()
            .filter(|t| runnable.contains(&t.key()))
            .collect();
        let paths = if tests.is_empty() {
            Vec::new()
        } else if brk.patch.is_empty() {
            c.refuse_all(&tests, &format!("commit {short} holds no ```diff block"));
            Vec::new()
        } else {
            break_paths(runner, &brk.patch)?.unwrap_or_else(|why| {
                c.refuse_all(&tests, &format!("the break in {short} {why}"));
                Vec::new()
            })
        };
        for t in tests.iter().filter(|_| !paths.is_empty()) {
            let package = match packages_of(report, &[(*t).clone()]) {
                Ok(owners) => owners.into_iter().next().unwrap_or_default(),
                Err(e) => {
                    c.refuse_all(&[t], &format!("its crate can't be told: {e}"));
                    continue;
                }
            };
            let compiled = known.compiled(runner, &package)?;
            let gated = known.gated(runner)?;
            if let Some(why) = paths
                .iter()
                .find_map(|p| unbuilt_refusal(p, &package, &gated, &compiled))
            {
                c.refuse_all(&[t], &format!("the break in {short}: {why}"));
            }
        }
        let open: Vec<&RustTest> = tests
            .iter()
            .copied()
            .filter(|t| !c.refused.contains_key(&t.key()))
            .collect();
        if !open.is_empty() && !paths.is_empty() {
            match broken_texts(runner, &mut known, (short, &brk.patch, &paths))? {
                Ok(diffs) => c.diffs = diffs,
                Err(why) => c.refuse_all(&open, &format!("the break in {short} {why}")),
            }
        }
        out.push(c);
    }
    Ok(out)
}

/// What the break runs share: the runner, the scope and limits the runs have, the targets results
/// are named by, and the branch's test code.
pub(super) struct BreakRuns<'a> {
    pub(super) runner: &'a Runner,
    pub(super) scope: &'a Scope,
    pub(super) limits: &'a Limits,
    pub(super) targets: &'a BTreeMap<String, String>,
    pub(super) test_code: &'a TestCode,
}

/// Why `test` didn't fail on an assertion of its own under the break in `short`, from the results
/// of the first run under it.
fn not_failed(test: &RustTest, events: &[TestEvent], short: &str) -> String {
    let last = events
        .iter()
        .rev()
        .find(|e| e.test == test.key() && e.event != "started");
    match last {
        Some(e) if e.event == "ok" => format!("it passes under the break in {short}"),
        Some(e) if e.event == "failed" && !e.timed_out() => {
            format!("it fails under the break in {short}, but not on an assertion of its own")
        }
        _ => format!("it has no pass or fail under the break in {short} (a timeout, or no result)"),
    }
}

/// Runs each checked break for the tests it names that passed unmutated and nothing has refused,
/// starting none once `elapsed` reaches `deadline`: each run fails them on an assertion of their
/// own or not, a second confirms those that failed, and a third, with the break undone, must pass
/// them. A test held by every break that names it is controlled.
pub(super) fn run_breaks(
    runs: &BreakRuns<'_>,
    checked: &[Checked<'_>],
    passed: &dyn Fn(&RustTest) -> bool,
    (deadline, elapsed): (Duration, &dyn Fn() -> Duration),
    leftovers: &mut dyn FnMut(&Ran, &[RustTest], &str),
    held: &mut Held,
) -> Result<(), Unjudged> {
    let runner = runs.runner;
    let mut late = false;
    for c in checked {
        let short = c.brk.short();
        let tests: Vec<RustTest> = c
            .brk
            .tests
            .iter()
            .filter(|t| !c.diffs.is_empty() && !held.unheld.contains_key(&t.key()) && passed(t))
            .cloned()
            .collect();
        if tests.is_empty() {
            continue;
        }
        if elapsed() >= deadline {
            if !late {
                say(&format!(
                    "falsify: the Rust half's {} deadline passed before the break in {short} ran",
                    span(deadline)
                ));
                late = true;
            }
            for t in &tests {
                held.unheld.insert(
                    t.key(),
                    format!(
                        "the Rust half's {} deadline passed before the break in {short} ran",
                        span(deadline)
                    ),
                );
            }
            continue;
        }
        let start = Instant::now();
        let paths: Vec<String> = c.diffs.iter().map(|(p, _)| p.clone()).collect();
        let unmutates: BTreeMap<&str, Unmutate> = c
            .diffs
            .iter()
            .map(|(path, diff)| (path.as_str(), unmutate(diff, path)))
            .collect();
        let is_test = |file: &str, line: usize| match unmutates.get(file) {
            Some(original) => runs.test_code.holds(original, file, line),
            None => runs.test_code.holds(&unmutate("", file), file, line),
        };
        let failed = |ran: &Ran, of: &[RustTest]| -> (Vec<TestEvent>, Vec<RustTest>) {
            let events = test_events(&ran.out, runs.targets);
            let failed = of
                .iter()
                .filter(|t| {
                    events
                        .iter()
                        .any(|e| e.test == t.key() && failed_on_assertion(e, is_test))
                })
                .cloned()
                .collect();
            (events, failed)
        };
        let (first, once, twice) = runner.with_break((short, &c.brk.patch, &paths), || {
            let ran = runner.run_tests(runs.scope, &nextest_filter(&tests), runs.limits)?;
            let (first, once) = failed(&ran, &tests);
            let twice = if once.is_empty() {
                Vec::new()
            } else {
                failed(
                    &runner.run_tests(runs.scope, &nextest_filter(&once), runs.limits)?,
                    &once,
                )
                .1
            };
            Ok((first, once, twice))
        })?;
        let passes_again: Box<dyn Fn(&RustTest) -> bool> = if twice.is_empty() {
            Box::new(|_| false)
        } else {
            let recheck = runner.run_tests(runs.scope, &nextest_filter(&twice), runs.limits)?;
            leftovers(&recheck, &twice, "recheck");
            Box::new(passing(&test_events(&recheck.out, runs.targets)))
        };
        let mut held_for = 0;
        for t in &tests {
            let why = if twice.contains(t) && passes_again(t) {
                held_for += 1;
                held.held.entry(t.key()).or_default().push(short.to_owned());
                continue;
            } else if twice.contains(t) {
                format!("it still fails with the break in {short} undone")
            } else if once.contains(t) {
                format!("it failed only once of two runs under the break in {short}")
            } else {
                not_failed(t, &first, short)
            };
            held.unheld.insert(t.key(), why);
        }
        say(&format!(
            "falsify: the break in {short}, against {}, held for {held_for} in {} s",
            counted(tests.len(), "new Rust test"),
            start.elapsed().as_secs_f64().round()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn test(path: &str) -> RustTest {
        RustTest {
            target: "bazhen-x".to_owned(),
            path: path.to_owned(),
        }
    }

    fn brk(commit: &str, guards: &[&str], controls: &[&str], patch: &str) -> Break {
        Break {
            commit: commit.to_owned(),
            guards: guards.iter().map(|g| (*g).to_owned()).collect(),
            controls: controls.iter().map(|c| (*c).to_owned()).collect(),
            patch: patch.to_owned(),
        }
    }

    #[test]
    fn takes_a_commit_s_control_lines_for_each_new_rust_test_they_name_by_its_whole_path() {
        let added = [
            test("tests::one"),
            test("tests::two"),
            test("m::tests::one"),
        ];
        let breaks = [
            brk("a", &[], &["tests::one: drop it", "x::tests::two: y"], "P"),
            brk("b", &["tests::two: z"], &[], "Q"),
            brk("c", &[], &["tests::one_more: x"], "R"),
            brk("d", &[], &["m::tests::one: x"], ""),
        ];
        assert_eq!(
            rust_breaks(&breaks, &added),
            [
                RustBreak {
                    commit: "a".to_owned(),
                    patch: "P".to_owned(),
                    tests: vec![test("tests::one")],
                },
                RustBreak {
                    commit: "d".to_owned(),
                    patch: String::new(),
                    tests: vec![test("m::tests::one")],
                },
            ]
        );
    }

    #[test]
    fn refuses_more_than_20_commits_with_a_rust_control_s_break_counting_none_without_one() {
        let of = |n: usize, patch: &str| -> Vec<RustBreak> {
            (0..n)
                .map(|i| RustBreak {
                    commit: format!("{i}"),
                    patch: patch.to_owned(),
                    tests: vec![test("tests::one")],
                })
                .collect()
        };
        let mut bare_too = of(20, "P");
        bare_too.extend(of(3, ""));
        assert_eq!(
            [
                too_many(&of(20, "P")),
                too_many(&bare_too),
                too_many(&of(21, "P"))
            ],
            [
                None,
                None,
                Some(
                    "falsify: 21 commits carry a Rust control's break, and falsify runs at most \
                     20. Give the controls of Rust tests that break the same code one commit."
                        .to_owned()
                )
            ]
        );
    }

    #[test]
    fn finds_each_artifact_s_dep_info_beside_what_it_wrote_but_a_build_script_s() {
        let output = [
            json!({"reason": "compiler-artifact", "target": {"kind": ["custom-build"]},
                   "filenames": ["/t/debug/build/x-1/build-script-build"]}),
            json!({"reason": "compiler-artifact", "target": {"kind": ["lib"]},
                   "filenames": ["/t/debug/deps/libx-1.rlib", "/t/debug/deps/libx-1.rmeta"]}),
            json!({"reason": "compiler-artifact", "target": {"kind": ["bin"]},
                   "filenames": ["/t/debug/x"], "executable": "/t/debug/x"}),
            json!({"reason": "build-finished", "success": true}),
        ]
        .map(|m| m.to_string())
        .join("\n");
        let paths = |ps: &[&str]| ps.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(
            dep_info_files(&format!("   Compiling x\n{output}\n")),
            [
                paths(&["/t/debug/deps/libx-1.d", "/t/debug/deps/x-1.d"]),
                paths(&["/t/debug/x.d"]),
            ]
        );
    }

    #[test]
    fn takes_a_feature_only_a_dev_dependency_turns_on_for_dev_only() {
        let metadata = json!({"packages": [
            {"name": "holder", "manifest_path": "/w/crates/holder/Cargo.toml",
             "features": {"default": ["base"], "tripwire": [], "base": [], "shared": []},
             "dependencies": [
                {"name": "holder", "kind": "dev", "features": ["tripwire", "base", "shared"]},
             ]},
            {"name": "daemon", "manifest_path": "/w/crates/daemon/Cargo.toml",
             "dependencies": [{"name": "holder", "kind": null, "features": ["shared"]}]},
            {"name": "outside", "manifest_path": "/elsewhere/Cargo.toml",
             "dependencies": [{"name": "outside", "kind": "dev", "features": ["t"]}]},
        ]});
        assert_eq!(
            dev_only_features(&metadata, "/w"),
            BTreeMap::from([("crates/holder/".to_owned(), vec!["tripwire".to_owned()])])
        );
    }

    #[test]
    fn refuses_a_break_that_changes_writes_or_inserts_a_line_compiled_only_for_tests() {
        const PATH: &str = "crates/x/src/lib.rs";
        let head = "fn b() -> u8 {\n    2\n}\n#[cfg(test)]\nmod tests {\n    fn t() {\n        assert_eq!(b(), 2);\n    }\n}\n";
        let refusal = |broken: &str, diff: &str| changes_test_code(PATH, (head, broken), diff, &[]);
        let product = head.replace("    2\n", "    0\n");
        let in_test = head.replace("(b(), 2)", "(b(), 0)");
        let gated = head.replace("fn b()", "#[cfg(test)]\nfn b()");
        let inserted = head.replace("    fn t() {\n", "    fn t() {\n        b();\n");
        assert_eq!(
            [
                refusal(&product, "@@ -2 +2 @@\n-    2\n+    0\n"),
                refusal(&in_test, "@@ -7 +7 @@\n-x\n+y\n"),
                refusal(&gated, "@@ -0,0 +1 @@\n+#[cfg(test)]\n"),
                refusal(&inserted, "@@ -6,0 +7 @@\n+        b();\n"),
            ],
            [
                None,
                Some(format!(
                    "changes line 7 of {PATH}, which compiles only for tests"
                )),
                Some(format!(
                    "writes line 1 of {PATH} as it breaks it, which compiles only for tests"
                )),
                Some(format!(
                    "writes line 7 of {PATH} as it breaks it, which compiles only for tests"
                )),
            ]
        );
    }

    #[test]
    fn refuses_a_break_that_adds_a_track_caller_in_a_cfg_attr_or_not() {
        const PATH: &str = "crates/x/src/lib.rs";
        let head = "#[track_caller]\nfn a() -> u8 {\n    1\n}\nfn b() -> u8 {\n    2\n}\n";
        let refusal = |broken: &str, diff: &str| adds_track_caller(PATH, (head, broken), diff);
        let marked = head.replace("fn b()", "#[track_caller]\nfn b()");
        let in_cfg_attr = head.replace("fn b()", "#[cfg_attr(test, track_caller)] fn b()");
        let moved = marked.replacen("#[track_caller]\n", "", 1);
        let in_marked = head.replace("    1\n", "    0\n");
        let kept = head.replace("#[track_caller]\n", "#[track_caller] #[inline]\n");
        let in_comment = head.replace("fn b()", "// #[track_caller]\nfn b()");
        let adds = |line: usize| {
            Some(format!(
                "adds a #[track_caller] at line {line} of {PATH}, which would have a panic in that \
                 function name its caller's line, the test's own among them"
            ))
        };
        assert_eq!(
            [
                refusal(&marked, "@@ -4,0 +5 @@\n+#[track_caller]\n"),
                refusal(
                    &in_cfg_attr,
                    "@@ -5 +5 @@\n-fn b() -> u8 {\n+#[cfg_attr(test, track_caller)] fn b() -> u8 {\n"
                ),
                refusal(
                    &moved,
                    "@@ -1 +0,0 @@\n-#[track_caller]\n@@ -4,0 +4 @@\n+#[track_caller]\n"
                ),
                refusal(&in_marked, "@@ -3 +3 @@\n-    1\n+    0\n"),
                refusal(
                    &kept,
                    "@@ -1 +1 @@\n-#[track_caller]\n+#[track_caller] #[inline]\n"
                ),
                refusal(&in_comment, "@@ -4,0 +5 @@\n+// #[track_caller]\n"),
            ],
            [adds(5), adds(5), adds(4), None, None, None]
        );
    }

    #[test]
    fn takes_a_change_of_a_literal_alone_for_a_change_of_code_but_not_one_of_comments_or_layout() {
        const PATH: &str = "crates/x/src/lib.rs";
        let head = "const SOCKET: &str = \"bazhen.sock\"; // the socket\nconst C: char = 'a';\n";
        let differs = |from: &str, to: &str| code_differs(PATH, head, &head.replace(from, to));
        assert_eq!(
            [
                differs("bazhen.sock", "x.sock"),
                differs("bazhen.sock", "bazhen .sock"),
                differs("'a'", "'b'"),
                differs("the socket", "its socket"),
                differs("= \"", "=\n    \""),
            ],
            [true, true, true, false, false]
        );
    }

    #[test]
    fn refuses_a_line_inserted_inside_test_code_that_cuts_it_short() {
        const PATH: &str = "crates/x/src/lib.rs";
        let head = "fn b() {\n    #[cfg(test)]\n    if x {\n    }\n    else {\n    }\n}\n";
        // The line parts the `if` from its `else`, so the broken text's test code ends before it.
        let broken = head.replace("    }\n    else", "    }\n    b();\n    else");
        assert_eq!(
            changes_test_code(PATH, (head, &broken), "@@ -4,0 +5 @@\n+    b();\n", &[]),
            Some(format!(
                "inserts a line after line 4 of {PATH}, inside code that compiles only for tests"
            ))
        );
    }
}
