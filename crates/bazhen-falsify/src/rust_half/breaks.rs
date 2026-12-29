//! A new Rust test's controls: a commit on the branch whose message holds a ```` ```diff ```` block
//! breaking code the test's crate compiles outside its tests, or a script that code names, and a
//! `Control:` line naming the test by its full path. Each break is checked before any test runs,
//! then applied in the worktree at HEAD after the unmutated run and before any mutant: the test
//! must fail under it twice on an assertion of its own, and pass again once it is undone.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bazhen_rails::Env;
use serde_json::Value;

use super::Limits;
use super::{
    LIST_TIME, RUN_MEMORY, Ran, Runner, TEST_BUILD, Unjudged, counted, git, git_said, isolated,
    passing, say, span, without_capped_report,
};
use crate::binaries::dep_info_sources;
use crate::build_scope::{Scope, package_dir};
use crate::controls::holds_path;
use crate::guards::{Break, numstat_paths, reshapes, unapplied};
use crate::mutants::{Unmutate, hunks, unmutate};
use crate::nextest::{RustTest, TestEvent, nextest_filter, packages_of, test_events};
use crate::rust_source::{Gate, cfg_test_spans, gated_module_files, literals, rust_code};
use crate::scratch_index::{Said, ScratchIndex, git_with, surely};
use crate::shard::Shard;
use crate::test_code::{TestCode, failed_on_assertion};
use crate::text::clipped;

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
    shard_of: &BTreeMap<String, usize>,
    added: Vec<RustTest>,
    breaks: Vec<RustBreak>,
) -> (Vec<RustTest>, Vec<RustBreak>, Vec<RustTest>) {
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

/// Cargo's arguments that build `package` with its features but those only a dev-dependency turns on:
/// what is compiled under one may lean on what the crate's dev-dependencies turn on elsewhere,
/// which its build without tests leaves out, and a break may change none of it anyway
/// ([`unbuilt_refusal`]).
fn build_features(metadata: &Value, root: &str, package: &str) -> Vec<String> {
    let left_out = package_dir(metadata, root, package)
        .and_then(|dir| dev_only_features(metadata, root).remove(&dir));
    let Some(left_out) = left_out else {
        return vec!["--all-features".to_owned()];
    };
    let kept: Vec<&str> = metadata
        .get("packages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|p| p.get("name").and_then(Value::as_str) == Some(package))
        .filter_map(|p| p.get("features").and_then(Value::as_object))
        .flat_map(|features| features.keys().map(String::as_str))
        .filter(|feature| !left_out.iter().any(|out| out == feature))
        .collect();
    vec!["--features".to_owned(), kept.join(",")]
}

/// The most errors of a failed build told in a verdict.
const TOLD_ERRORS: usize = 3;

/// Why a `cargo build --message-format json` failed, in one line: the first errors it reports in
/// `out`, each with its place, and how many more there are; else what it said on stderr, `said`,
/// from its first error on, or its last lines.
fn why_failed(out: &str, said: &str) -> String {
    let one_line = |text: &str| clipped(text.lines().next().unwrap_or_default().trim());
    let mut errors: Vec<String> = out
        .lines()
        .filter(|line| line.starts_with('{'))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|m| m.get("message").cloned())
        .filter(|m| m.get("level").and_then(Value::as_str) == Some("error"))
        .filter_map(|m| {
            let text = m.get("message").and_then(Value::as_str)?;
            let code = m
                .pointer("/code/code")
                .and_then(Value::as_str)
                .map_or_else(String::new, |code| format!("[{code}]"));
            let place = m
                .get("spans")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find(|s| s.get("is_primary").and_then(Value::as_bool) == Some(true))
                .and_then(|s| {
                    Some((
                        s.get("file_name")?.as_str()?,
                        s.get("line_start")?.as_u64()?,
                    ))
                })
                .map_or_else(String::new, |(file, line)| format!(" ({file}:{line})"));
            // Rustc's count of its errors, which is none of them.
            (!text.starts_with("aborting due to "))
                .then(|| format!("error{code}: {}{place}", one_line(text)))
        })
        .collect();
    if errors.is_empty() {
        let said = without_capped_report(said);
        let lines: Vec<String> = said
            .lines()
            .map(one_line)
            .filter(|line| !line.is_empty())
            .collect();
        let from = lines
            .iter()
            .position(|line| line.starts_with("error"))
            .unwrap_or(lines.len().saturating_sub(TOLD_ERRORS));
        errors = lines.into_iter().skip(from).take(TOLD_ERRORS).collect();
    } else if errors.len() > TOLD_ERRORS {
        let more = errors.len() - TOLD_ERRORS;
        errors.truncate(TOLD_ERRORS);
        errors.push(format!("and {more} more"));
    }
    if errors.is_empty() {
        return "it said nothing".to_owned();
    }
    errors.join("; ")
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

/// `text`, a shell script, without its whole-line `#` comments but a `#!` first line. A `#` line
/// inside a here-document goes too, so a break changing only one is refused.
fn shell_code(text: &str) -> String {
    text.lines()
        .enumerate()
        .filter(|(at, line)| {
            let line = line.trim_start();
            !line.starts_with('#') || (*at == 0 && line.starts_with("#!"))
        })
        .map(|(_, line)| line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `before` and `after`, a file's text, differ in code: in Rust, comments and layout
/// aside, a literal's text counting; in a shell script, whole-line comments and whitespace aside;
/// else, whitespace aside.
fn code_differs(path: &str, before: &str, after: &str) -> bool {
    if is_rust(path) {
        bare(&rust_code(before)) != bare(&rust_code(after)) || literals(before) != literals(after)
    } else if is_shell(path) {
        bare(&shell_code(before)) != bare(&shell_code(after))
    } else {
        bare(before) != bare(after)
    }
}

impl Runner {
    /// The files of the worktree, by their paths in it, that `cargo build -p <package>`, with the
    /// test build's options but its tests and the features only they turn on ([`build_features`]),
    /// compiles: what the dep-info of each artifact it reports names, a build script's aside. Or
    /// why they can't be told.
    fn compiled(
        &self,
        metadata: &Value,
        package: &str,
        root: &str,
    ) -> Result<Result<BTreeSet<String>, String>, Unjudged> {
        let mut command = self.capped()?;
        command.args(["--memory", RUN_MEMORY, "--time", LIST_TIME, "--"]);
        command.args(["cargo", "build", "-p", package]);
        command.args(build_features(metadata, root, package));
        command.args(TEST_BUILD.iter().filter(|arg| **arg != "--all-features"));
        command.args(["--message-format", "json"]);
        let (ok, out, said) =
            self.capture_telling(command, "falsify-build.json", "falsify-build.err")?;
        if !ok {
            return Ok(Err(format!(
                "`cargo build -p {package}` fails at HEAD, without the break, so what it compiles \
                 is unknown: {}",
                why_failed(&out, &said)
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
        let apply = ["apply", "--recount", &file];
        let ran = match patched(&apply, git_said(&apply, &self.dir, &self.env)?)? {
            Ok(_) => body(),
            Err(said) => Err(Unjudged::Refused(format!(
                "falsify: couldn't apply the break in {short}: {}",
                said.replace('\n', "; ")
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

/// Whether `path` names a shell script.
fn is_shell(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .is_some_and(|e| e == "sh")
}

/// Whether `path` names a Rust source file.
fn is_rust(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .is_some_and(|e| e == "rs")
}

/// What `git apply` (`args`) printed, or what it said when it refused the patch, which is exit 1.
/// Any other failure is git's own and ends the run.
fn patched(args: &[&str], said: Said) -> Result<Result<String, String>, Unjudged> {
    match said {
        Ok(out) => Ok(Ok(out)),
        Err((Some(1), said)) => Ok(Err(said)),
        Err((_, said)) => Err(Unjudged::Refused(format!(
            "falsify: git {} failed, and not by refusing the patch: {said}",
            args.join(" ")
        ))),
    }
}

/// The checkout a check of breaks reads HEAD from, and the environment its git runs in.
#[derive(Clone, Copy)]
pub(super) struct Checkout<'a> {
    pub(super) dir: &'a Path,
    pub(super) env: &'a Env,
}

/// What the check of breaks asks beside the source: falsify answers from nextest's list and from
/// cargo ([`ByBuild`]).
pub(super) trait Answers {
    /// The package `test` is in, or why it can't be told.
    fn package(&self, test: &RustTest) -> Result<String, String>;

    /// `cargo metadata` of the tree, or why it can't be had.
    fn metadata(&self) -> Result<Result<Value, String>, Unjudged>;

    /// The files under `root`, by their paths in it, that `package`'s non-test build compiles, or
    /// why they can't be told; `metadata` is the tree's.
    fn compiled(
        &self,
        metadata: &Value,
        package: &str,
        root: &str,
    ) -> Result<Result<BTreeSet<String>, String>, Unjudged>;
}

/// The answers of nextest's list `report` and of cargo, which builds a crate to say what it
/// compiles.
pub(super) struct ByBuild<'a> {
    pub(super) runner: &'a Runner,
    pub(super) report: &'a Value,
}

impl Answers for ByBuild<'_> {
    fn package(&self, test: &RustTest) -> Result<String, String> {
        packages_of(self.report, std::slice::from_ref(test))
            .map(|owners| owners.into_iter().next().unwrap_or_default())
            .map_err(|e| e.to_string())
    }

    fn metadata(&self) -> Result<Result<Value, String>, Unjudged> {
        self.runner.metadata()
    }

    fn compiled(
        &self,
        metadata: &Value,
        package: &str,
        root: &str,
    ) -> Result<Result<BTreeSet<String>, String>, Unjudged> {
        self.runner.compiled(metadata, package, root)
    }
}

/// Why git can't parse `patch` at all, if it can't: `git apply` exits 128 for it, which ends a
/// judging run rather than refusing the break.
pub(super) fn unparsed(checkout: Checkout<'_>, patch: &str) -> Result<Option<String>, Unjudged> {
    let args = ["apply", "--recount", "--numstat", "-"];
    let said = git_with(&args, checkout.dir, &isolated(checkout.env), Some(patch))?;
    Ok(match said {
        Err((code, said)) if code != Some(1) => Some(said.replace('\n', "; ")),
        _ => None,
    })
}

/// HEAD's tree on an index of falsify's own, where one break is applied to be read: the worktree
/// stays as it is.
struct OnIndex<'a> {
    checkout: Checkout<'a>,
    index: ScratchIndex,
}

impl<'a> OnIndex<'a> {
    fn new(checkout: Checkout<'a>) -> Result<Self, Unjudged> {
        let on = Self {
            checkout,
            index: ScratchIndex::new(checkout.env)?,
        };
        on.read(&["read-tree", "HEAD"])?;
        Ok(on)
    }

    fn git(&self, args: &[&str], input: Option<&str>) -> Result<Said, Unjudged> {
        self.index
            .git((self.checkout.dir, self.checkout.env), args, input)
    }

    fn read(&self, args: &[&str]) -> Result<String, Unjudged> {
        surely(args, self.git(args, None)?)
    }

    /// The text of `path` at `rev`, or in the index when that is empty.
    fn text(&self, rev: &str, path: &str) -> Result<String, Unjudged> {
        let args = ["cat-file", "blob", &format!("{rev}:{path}")];
        let checkout = (self.checkout.dir, self.checkout.env);
        surely(&args, self.index.git_exactly(checkout, &args)?)
    }

    /// Applies `patch`: the files it modifies, or why it may not be a break. It doesn't read as a
    /// patch, doesn't apply to HEAD, or does more than modify text.
    fn apply(&self, patch: &str) -> Result<Result<Vec<String>, String>, Unjudged> {
        let apply = |flags: &[&str]| {
            let mut args = vec!["apply", "--recount"];
            args.extend(flags);
            args.push("-");
            patched(&args, self.git(&args, Some(patch))?)
        };
        let (numstat, summary) = match (apply(&["--numstat", "-z"])?, apply(&["--summary"])?) {
            (Ok(numstat), Ok(summary)) => (numstat, summary),
            (Err(said), _) | (_, Err(said)) => {
                return Ok(Err(format!(
                    "doesn't read as a patch: {}",
                    said.replace('\n', "; ")
                )));
            }
        };
        if let Err(said) = apply(&["--cached"])? {
            return Ok(Err(unapplied(&said)));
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

/// The file name of `path` when it is a shell script at the top of `scripts/`.
fn script_name(path: &str) -> Option<&str> {
    let name = path.strip_prefix("scripts/")?;
    let stem = name.strip_suffix(".sh")?;
    (!stem.is_empty() && !name.contains('/')).then_some(name)
}

/// What a string `literal` holds, as [`literals`] gives it, escapes as written; `None` for a char.
fn unquoted(literal: &str) -> Option<&str> {
    let text = literal.strip_prefix(['b', 'c']).unwrap_or(literal);
    let text = text.strip_prefix('r').unwrap_or(text);
    let hashes = "#".repeat(text.len() - text.trim_start_matches('#').len());
    text.strip_prefix(hashes.as_str())?
        .strip_prefix('"')?
        .strip_suffix(hashes.as_str())?
        .strip_suffix('"')
}

/// Whether a Rust source of `sources` under `dir`, as `crates/x/`, that the crate's non-test build
/// compiles (`compiled`) names the script `name` in a string literal: one holding `name` alone, or
/// ending in `/` and `name`. A whole file counts: one only tests compile opens no script, though a
/// test module inside a compiled file does.
fn names_script(
    sources: &BTreeMap<String, String>,
    compiled: &BTreeSet<String>,
    dir: &str,
    name: &str,
) -> bool {
    let tail = format!("/{name}");
    sources
        .iter()
        .filter(|(path, _)| path.starts_with(dir) && compiled.contains(path.as_str()))
        .flat_map(|(_, text)| literals(text))
        .any(|literal| unquoted(&literal).is_some_and(|s| s == name || s.ends_with(&tail)))
}

/// The scripts at the top of `scripts/` that the TOML `text` names, by a key or by a word of a
/// string value, as `scripts/<name>.sh` alone or after a `/`; or why it can't be read. A word is
/// a run of the characters a path is written with here (`A-Z a-z 0-9 . _ / -`), so a script
/// written as `scripts/x.sh::close`, in quotes, after `$root/` or before a comma is found.
fn scripts_named(text: &str) -> Result<BTreeSet<String>, String> {
    fn take(text: &str, out: &mut BTreeSet<String>) {
        let in_path = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-');
        for word in text.split(|c: char| !in_path(c)) {
            let path = word
                .rfind("/scripts/")
                .and_then(|at| word.get(at + 1..))
                .unwrap_or(word);
            if script_name(path).is_some() {
                out.insert(path.to_owned());
            }
        }
    }
    fn walk(value: &toml::Value, out: &mut BTreeSet<String>) {
        match value {
            toml::Value::String(s) => take(s, out),
            toml::Value::Array(items) => items.iter().for_each(|v| walk(v, out)),
            toml::Value::Table(table) => {
                for (key, v) in table {
                    take(key, out);
                    walk(v, out);
                }
            }
            _ => {}
        }
    }
    let value: toml::Value = toml::from_str(text).map_err(|e| e.message().to_owned())?;
    let mut out = BTreeSet::new();
    walk(&value, &mut out);
    Ok(out)
}

/// The files at HEAD whose scripts no break may change, each with why: cargo's configs, whose
/// runner starts every test binary a run starts, and the list of what may send a signal.
/// `capped-runner.sh`, when a run isn't marked, starts `xtask.sh`; letting a break change
/// `xtask.sh` is safe only because falsify always runs its tests under the rail tree's `capped`,
/// which marks the run (`BZ_CAPPED_RUN`), so the worktree's `xtask.sh` never starts a test.
const SCRIPT_GUARDS: [(&str, &str); 3] = [
    (
        ".cargo/config.toml",
        "which starts every test binary falsify runs",
    ),
    (
        ".cargo/config",
        "which starts every test binary falsify runs",
    ),
    (
        "standards/signals.toml",
        "the list of what may send a signal",
    ),
];

/// Why a break may not change `path`, the script `name` at the top of `scripts/`, for a test of
/// the crate in `dir`, if it may not: `refused` names it, with why, or no Rust source of the crate
/// that its non-test build compiles (`compiled`) names it in a string literal.
fn script_refusal(
    (path, name): (&str, &str),
    (dir, compiled): (&str, &BTreeSet<String>),
    sources: &BTreeMap<String, String>,
    refused: &BTreeMap<String, String>,
) -> Option<String> {
    if let Some(why) = refused.get(path) {
        return Some(why.clone());
    }
    (!names_script(sources, compiled, dir, name)).then(|| {
        format!(
            "{path} is a script no Rust source under {dir} that its non-test build compiles \
             names in a string literal"
        )
    })
}

/// What the check of each break reads once: the worktree's root, cargo's metadata, what each
/// crate's non-test build compiles, and the module files compiled only under a gate.
struct Known<'a> {
    checkout: Checkout<'a>,
    answers: &'a dyn Answers,
    root: String,
    sources: &'a BTreeMap<String, String>,
    metadata: Option<Result<Value, String>>,
    compiled: BTreeMap<String, Result<BTreeSet<String>, String>>,
    gated: Option<BTreeMap<String, Gate>>,
    guarded: Option<Result<BTreeMap<String, String>, String>>,
}

impl Known<'_> {
    /// The scripts [`SCRIPT_GUARDS`] name at HEAD, each with why no break may change it, read
    /// through git the first time it is asked; or why they can't be told.
    fn guarded(&mut self) -> Result<Result<BTreeMap<String, String>, String>, Unjudged> {
        if let Some(guarded) = &self.guarded {
            return Ok(guarded.clone());
        }
        let mut out = Ok(BTreeMap::new());
        for (file, what) in SCRIPT_GUARDS {
            let at_head = |args: &[&str]| git(args, self.checkout.dir, self.checkout.env);
            if at_head(&["ls-tree", "--full-tree", "--name-only", "HEAD", "--", file])?.is_empty() {
                continue;
            }
            let text = at_head(&["cat-file", "blob", &format!("HEAD:{file}")])?;
            match scripts_named(&text) {
                Ok(scripts) => {
                    if let Ok(map) = &mut out {
                        for script in scripts {
                            map.entry(script.clone())
                                .or_insert_with(|| format!("{script} is named by {file}, {what}"));
                        }
                    }
                }
                Err(why) => {
                    out = Err(format!("{file} can't be read as TOML: {why}"));
                    break;
                }
            }
        }
        self.guarded = Some(out.clone());
        Ok(out)
    }

    /// Why a break may not change `path`, the script `name`, for a test of `package`
    /// ([`script_refusal`]), if it may not.
    fn script_refusal(
        &mut self,
        (path, name): (&str, &str),
        package: &str,
    ) -> Result<Option<String>, Unjudged> {
        let refused = match self.guarded()? {
            Ok(refused) => refused,
            Err(why) => return Ok(Some(format!("{path} can't be checked: {why}"))),
        };
        if self.metadata.is_none() {
            self.metadata = Some(self.answers.metadata()?);
        }
        let dir = match &self.metadata {
            Some(Ok(metadata)) => package_dir(metadata, &self.root, package),
            Some(Err(why)) => return Ok(Some(format!("{path} can't be checked: {why}"))),
            None => None,
        };
        let compiled = match self.compiled(package)? {
            Ok(compiled) => compiled,
            Err(why) => return Ok(Some(format!("{path} can't be checked: {why}"))),
        };
        Ok(match dir {
            Some(dir) => script_refusal((path, name), (&dir, &compiled), self.sources, &refused),
            None => Some(format!(
                "{path} can't be checked: the folder of {package} can't be told"
            )),
        })
    }

    /// What `package`'s non-test build compiles, built the first time it is asked.
    fn compiled(&mut self, package: &str) -> Result<Result<BTreeSet<String>, String>, Unjudged> {
        if let Some(files) = self.compiled.get(package) {
            return Ok(files.clone());
        }
        if self.metadata.is_none() {
            self.metadata = Some(self.answers.metadata()?);
        }
        let files = match &self.metadata {
            Some(Ok(metadata)) => self.answers.compiled(metadata, package, &self.root)?,
            Some(Err(why)) => Err(why.clone()),
            None => Ok(BTreeSet::new()),
        };
        self.compiled.insert(package.to_owned(), files.clone());
        Ok(files)
    }

    /// The module files of the branch compiled only under tests or a dev-only feature of their
    /// crate (`gated_module_files`), found the first time it is asked. With no metadata, only
    /// those under tests: a Rust file's break is refused anyway when its dev-only features can't
    /// be told.
    fn gated(&mut self) -> Result<BTreeMap<String, Gate>, Unjudged> {
        if let Some(gated) = &self.gated {
            return Ok(gated.clone());
        }
        if self.metadata.is_none() {
            self.metadata = Some(self.answers.metadata()?);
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
    fn dev_features(&mut self, path: &str) -> Result<Result<Vec<String>, String>, Unjudged> {
        if self.metadata.is_none() {
            self.metadata = Some(self.answers.metadata()?);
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

/// The diff against HEAD, at no context, of each of `paths`, which the break applied `on` an index
/// changes; or why the break may not run: it adds a `#[track_caller]`, changes code compiled only
/// for tests, or changes no code at all.
fn broken_diffs(
    on: &OnIndex<'_>,
    known: &mut Known<'_>,
    paths: &[String],
) -> Result<Result<Vec<(String, String)>, String>, Unjudged> {
    let mut heads = Vec::new();
    let mut broken = Vec::new();
    for path in paths {
        heads.push(on.text("HEAD", path)?);
        let text = on.text("", path)?;
        let diff = [
            "diff",
            "--cached",
            "-U0",
            "--no-color",
            "--no-ext-diff",
            "HEAD",
            "--",
            path,
        ];
        broken.push((text, on.read(&diff)?));
    }
    for ((path, head), (text, diff)) in paths.iter().zip(&heads).zip(&broken) {
        if !is_rust(path) {
            continue;
        }
        if let Some(why) = adds_track_caller(path, (head, text), diff) {
            return Ok(Err(why));
        }
        let features = match known.dev_features(path)? {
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
/// crate compiles, never a build script or a test module, or of scripts at the top of `scripts/`
/// the crate names and [`SCRIPT_GUARDS`] don't (`script_refusal`); change code; add no
/// `#[track_caller]` (`adds_track_caller`); and change no code compiled only for tests
/// (`changes_test_code`).
pub(super) fn check<'a>(
    checkout: Checkout<'_>,
    answers: &dyn Answers,
    sources: &BTreeMap<String, String>,
    breaks: &'a [RustBreak],
    runnable: &BTreeSet<String>,
) -> Result<Vec<Checked<'a>>, Unjudged> {
    let mut known = Known {
        checkout,
        answers,
        root: checkout.dir.canonicalize()?.to_string_lossy().into_owned(),
        sources,
        metadata: None,
        compiled: BTreeMap::new(),
        gated: None,
        guarded: None,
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
        let mut on = None;
        let paths = if tests.is_empty() {
            Vec::new()
        } else if brk.patch.is_empty() {
            c.refuse_all(&tests, &format!("commit {short} holds no ```diff block"));
            Vec::new()
        } else {
            let on = on.insert(OnIndex::new(checkout)?);
            on.apply(&brk.patch)?.unwrap_or_else(|why| {
                c.refuse_all(&tests, &format!("the break in {short} {why}"));
                Vec::new()
            })
        };
        for t in tests.iter().filter(|_| !paths.is_empty()) {
            let package = match answers.package(t) {
                Ok(package) => package,
                Err(e) => {
                    c.refuse_all(&[t], &format!("its crate can't be told: {e}"));
                    continue;
                }
            };
            for path in &paths {
                let refusal = if let Some(name) = script_name(path) {
                    known.script_refusal((path, name), &package)?
                } else {
                    let compiled = known.compiled(&package)?;
                    let gated = known.gated()?;
                    unbuilt_refusal(path, &package, &gated, &compiled)
                };
                if let Some(why) = refusal {
                    c.refuse_all(&[t], &format!("the break in {short}: {why}"));
                    break;
                }
            }
        }
        let open: Vec<&RustTest> = tests
            .iter()
            .copied()
            .filter(|t| !c.refused.contains_key(&t.key()))
            .collect();
        if let Some(on) = &on
            && !open.is_empty()
            && !paths.is_empty()
        {
            match broken_diffs(on, &mut known, &paths)? {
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
    use std::ffi::OsString;

    use bazhen_rails::Env;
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

    /// A repository whose one commit holds a crate's source, and a runner on it.
    struct OnRepo {
        runner: Runner,
    }

    impl Drop for OnRepo {
        fn drop(&mut self) {
            // A folder it can't delete is only space in the temporary folder.
            let _ = fs::remove_dir_all(&self.runner.dir);
        }
    }

    const LIB: &str = "crates/x/src/lib.rs";

    impl OnRepo {
        fn new(name: &str, lib: &[u8]) -> Result<Self, Unjudged> {
            let on = Self::bare(name)?;
            fs::create_dir_all(on.runner.dir.join("crates/x/src"))?;
            fs::write(on.runner.dir.join(LIB), lib)?;
            let steps: [&[&str]; 5] = [
                &["init", "--quiet", "--initial-branch=main"],
                &["config", "user.name", "Falsify Test"],
                &["config", "user.email", "falsify@example.com"],
                &["add", "."],
                &["commit", "--quiet", "-m", "head"],
            ];
            for args in steps {
                git(args, &on.runner.dir, &on.runner.env)?;
            }
            Ok(on)
        }

        /// A runner on a folder that is no repository, so any git call there fails.
        fn bare(name: &str) -> Result<Self, Unjudged> {
            let dir =
                std::env::temp_dir().join(format!("falsify-breaks-{name}-{}", std::process::id()));
            fs::create_dir_all(&dir)?;
            let mut env: Env = ["PATH", "HOME"]
                .iter()
                .filter_map(|k| Some((OsString::from(k), std::env::var_os(k)?)))
                .collect();
            env.insert("GIT_CONFIG_GLOBAL".into(), "/dev/null".into());
            env.insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
            Ok(Self {
                runner: Runner {
                    dir: dir.clone(),
                    scratch: dir.clone(),
                    rail_root: dir,
                    env,
                    cargo_env: Env::new(),
                    timeout_ms: 0,
                    timeout_set: false,
                },
            })
        }

        fn checkout(&self) -> Checkout<'_> {
            Checkout {
                dir: &self.runner.dir,
                env: &self.runner.env,
            }
        }

        /// Answers from a list that holds no test.
        fn answers(&self) -> ByBuild<'_> {
            ByBuild {
                runner: &self.runner,
                report: &Value::Null,
            }
        }

        /// Why `patch` is refused as the break of a test, `runnable` or not.
        fn refused(&self, patch: &str, runnable: bool) -> Result<Vec<String>, Unjudged> {
            let test = test("tests::a");
            let brk = RustBreak {
                commit: "0123456789abcdef".to_owned(),
                patch: patch.to_owned(),
                tests: vec![test.clone()],
            };
            let runnable = runnable.then(|| test.key()).into_iter().collect();
            let checked = check(
                self.checkout(),
                &self.answers(),
                &BTreeMap::new(),
                std::slice::from_ref(&brk),
                &runnable,
            )?;
            Ok(checked
                .into_iter()
                .flat_map(|c| c.refused.into_values())
                .collect())
        }
    }

    #[test]
    fn takes_only_git_s_exit_1_for_a_refusal_of_the_patch() {
        let said = |code| patched(&["apply"], Err((code, "why".to_owned())));
        assert!(matches!(said(Some(1)), Ok(Err(why)) if why == "why"));
        for code in [Some(128), None] {
            assert!(
                matches!(said(code), Err(Unjudged::Refused(why)) if why.contains("not by refusing")),
                "{code:?}"
            );
        }
    }

    #[test]
    fn refuses_a_break_of_a_file_head_lacks_or_that_does_more_than_modify_text()
    -> Result<(), Unjudged> {
        let on = OnRepo::new("reshapes", b"fn a() -> u8 {\n    1\n}\n")?;
        let header = format!("diff --git a/{LIB} b/{LIB}\n");
        let only_text = "must only modify text";
        fs::write(on.runner.dir.join(LIB), b"\0")?;
        let binary = git(&["diff", "--binary"], &on.runner.dir, &on.runner.env)?;
        assert!(binary.contains("GIT binary patch"), "{binary}");
        for (name, patch, why) in [
            (
                "missing",
                "--- a/crates/x/src/gone.rs\n+++ b/crates/x/src/gone.rs\n@@ -1 +1 @@\n-1\n+2\n"
                    .to_owned(),
                "crates/x/src/gone.rs: does not exist in index",
            ),
            (
                "creates",
                "diff --git a/n.rs b/n.rs\nnew file mode 100644\n--- /dev/null\n+++ b/n.rs\n\
                 @@ -0,0 +1 @@\n+x\n"
                    .to_owned(),
                only_text,
            ),
            (
                "renames",
                format!(
                    "diff --git a/{LIB} b/y.rs\nsimilarity index 100%\nrename from {LIB}\n\
                     rename to y.rs\n"
                ),
                only_text,
            ),
            (
                "mode",
                format!("{header}old mode 100644\nnew mode 100755\n"),
                only_text,
            ),
            (
                "binary, its bytes left out",
                format!(
                    "{header}index 1111111..2222222 100644\nBinary files a/{LIB} and b/{LIB} \
                     differ\n"
                ),
                "cannot apply binary patch",
            ),
            ("binary", binary, only_text),
        ] {
            let refused = on.refused(&patch, true)?;
            assert!(
                matches!(refused.as_slice(), [one] if one.contains(why)),
                "{name}: {refused:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn runs_no_git_for_a_break_with_no_patch_or_no_test_to_run() -> Result<(), Unjudged> {
        let on = OnRepo::bare("no-git")?;
        let none = on.refused("", true);
        assert!(
            matches!(&none, Ok(why) if *why == ["commit 0123456789ab holds no ```diff block"]),
            "{none:?}"
        );
        let elsewhere = on.refused("a patch", false);
        assert!(
            matches!(&elsewhere, Ok(why) if why.is_empty()),
            "{elsewhere:?}"
        );
        Ok(())
    }

    #[test]
    fn ends_the_run_on_a_broken_file_that_isn_t_utf_8() -> Result<(), Unjudged> {
        let (valid, invalid) = (b"// a\nfn a() {}\n", b"// \xff\nfn a() {}\n");
        // HEAD's copy, then the break's alone.
        for (name, head, broken, rev) in [
            ("utf-8-head", &invalid[..], &invalid[..], "HEAD:"),
            ("utf-8-broken", &valid[..], &invalid[..], ":"),
        ] {
            let on = OnRepo::new(name, head)?;
            let index = OnIndex::new(on.checkout())?;
            fs::write(on.runner.dir.join(LIB), broken)?;
            index.read(&["update-index", LIB])?;
            let sources = BTreeMap::new();
            let answers = on.answers();
            let mut known = Known {
                checkout: on.checkout(),
                answers: &answers,
                root: String::new(),
                sources: &sources,
                metadata: Some(Err("not read".to_owned())),
                compiled: BTreeMap::new(),
                gated: None,
                guarded: None,
            };
            let read = broken_diffs(&index, &mut known, &[LIB.to_owned()]);
            let why = format!("blob {rev}{LIB} printed what isn't valid UTF-8");
            assert!(
                matches!(&read, Err(Unjudged::Refused(said)) if said.contains(&why)),
                "{name}: {read:?}"
            );
        }
        Ok(())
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
    fn builds_a_crate_without_what_only_dev_dependencies_turn_on_and_any_other_with_every_feature()
    {
        let metadata = json!({"packages": [
            {"name": "daemon", "manifest_path": "/w/crates/daemon/Cargo.toml",
             "features": {"packed": [], "testing": ["tokio/test-util"], "quick": []},
             "dependencies": [
                {"name": "store", "kind": null, "features": []},
                {"name": "store", "kind": "dev", "features": ["testing"]},
                {"name": "daemon", "kind": "dev", "features": ["testing"]},
             ]},
            {"name": "store", "manifest_path": "/w/crates/store/Cargo.toml",
             "features": {"testing": []}, "dependencies": []},
            {"name": "cli", "manifest_path": "/w/crates/cli/Cargo.toml",
             "features": {"packed": []},
             "dependencies": [{"name": "daemon", "kind": "dev", "features": ["testing"]}]},
        ]});
        assert_eq!(
            ["daemon", "store", "cli"].map(|package| build_features(&metadata, "/w", package)),
            [
                vec!["--features".to_owned(), "packed,quick".to_owned()],
                vec!["--features".to_owned(), String::new()],
                vec!["--all-features".to_owned()],
            ]
        );
    }

    #[test]
    fn says_why_a_build_failed_by_its_first_errors_each_with_its_place_or_by_what_cargo_said() {
        let error = |code: Option<&str>, text: &str, line: u64| {
            json!({"reason": "compiler-message", "message": {
            "level": "error", "message": text, "code": code.map(|c| json!({"code": c})),
            "spans": [
                {"is_primary": false, "file_name": "b.rs", "line_start": 1},
                {"is_primary": true, "file_name": "a.rs", "line_start": line},
            ]}})
            .to_string()
        };
        let warning = json!({"reason": "compiler-message", "message": {
            "level": "warning", "message": "unused", "code": null, "spans": []}});
        let end = json!({"reason": "compiler-message", "message": {
            "level": "error", "message": "aborting due to 2 previous errors", "code": null,
            "spans": []}});
        let out = |errors: &[String]| format!("{warning}\n{}\n{end}\n", errors.join("\n"));
        let two = [
            error(Some("E0432"), "unresolved import `x`", 3),
            error(None, "expected one of `;`\nor `}`", 5),
        ];
        let four: Vec<String> = (1..=4).map(|n| error(None, "no such name", n)).collect();
        let said =
            "   Compiling x v0.1.0\nerror: could not compile `x` (lib)\ncapped: peak 1 GiB\n";
        let killed = "   Compiling x v0.1.0\ncapped: killed it at 6 GiB\ncapped: peak 6 GiB\n";
        assert_eq!(
            [
                why_failed(&out(&two), said),
                why_failed(&out(&four), said),
                why_failed("", said),
                why_failed("", killed),
                why_failed("", ""),
            ],
            [
                "error[E0432]: unresolved import `x` (a.rs:3); error: expected one of `;` (a.rs:5)",
                "error: no such name (a.rs:1); error: no such name (a.rs:2); error: no such name \
                 (a.rs:3); and 1 more",
                "error: could not compile `x` (lib)",
                "Compiling x v0.1.0; capped: killed it at 6 GiB",
                "it said nothing",
            ]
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

    #[test]
    fn lets_a_break_change_a_top_level_script_a_source_of_the_test_s_crate_names_in_a_literal() {
        let sources = BTreeMap::from([
            (
                "crates/x/src/w.rs".to_owned(),
                "fn f() {\n    root.join(\"xtask.sh\");\n    let _ = \"scripts/kept.sh\";\n    \
                 let _ = r#\"../scripts/lint.sh\"#;\n    let _ = \"myrun.sh\";\n    \
                 // scripts/gone.sh\n}\n"
                    .to_owned(),
            ),
            (
                "crates/y/src/lib.rs".to_owned(),
                "const S: &str = \"scripts/other.sh\";\n".to_owned(),
            ),
            (
                "crates/x/tests/t.rs".to_owned(),
                "const S: &str = \"scripts/tested.sh\";\n".to_owned(),
            ),
        ]);
        let compiled =
            BTreeSet::from(["crates/x/src/w.rs", "crates/y/src/lib.rs"].map(str::to_owned));
        let refused = BTreeMap::from([(
            "scripts/kept.sh".to_owned(),
            "scripts/kept.sh is named by f, why".to_owned(),
        )]);
        let refusal = |path: &str| {
            let name = script_name(path)?;
            script_refusal((path, name), ("crates/x/", &compiled), &sources, &refused)
        };
        let unnamed = |path: &str| {
            Some(format!(
                "{path} is a script no Rust source under crates/x/ that its non-test build \
                 compiles names in a string literal"
            ))
        };
        assert_eq!(
            [
                "scripts/xtask.sh",
                "scripts/lint.sh",
                "scripts/kept.sh",
                "scripts/run.sh",
                "scripts/other.sh",
                "scripts/gone.sh",
                "scripts/tested.sh",
            ]
            .map(refusal),
            [
                None,
                None,
                Some("scripts/kept.sh is named by f, why".to_owned()),
                unnamed("scripts/run.sh"),
                unnamed("scripts/other.sh"),
                unnamed("scripts/gone.sh"),
                unnamed("scripts/tested.sh"),
            ]
        );
    }

    #[test]
    fn takes_only_a_shell_script_at_the_top_of_scripts_for_a_script() {
        assert_eq!(
            [
                "scripts/xtask.sh",
                "scripts/x/xtask.sh",
                "scripts/run.ts",
                "scripts/.sh",
                "crates/x/scripts/xtask.sh",
            ]
            .map(script_name),
            [Some("xtask.sh"), None, None, None, None]
        );
    }

    #[test]
    fn finds_each_script_a_toml_names_by_a_key_or_a_word_of_a_string_but_not_in_a_comment() {
        let text = "# the gates run scripts/xtask.sh\n[target.'cfg(all())']\n\
                    runner = [\"scripts/capped-runner.sh\", \"--test-binary\", \"--\"]\n\
                    [a]\nb = \"env /w/scripts/b.sh --x\"\nc = \"scripts/sub/c.sh\"\n\
                    [[d.\"scripts/d.sh\"]]\ne = 1\n\
                    [f]\ng = 'scripts/g.sh::close,scripts/h.sh, \"scripts/i.sh\" (scripts/j.sh)'\n\
                    k = '$root/scripts/k.sh scripts/l.sh.bak xscripts/m.sh'\n";
        assert_eq!(
            [scripts_named(text), scripts_named("a = [")],
            [
                Ok(BTreeSet::from(
                    [
                        "scripts/b.sh",
                        "scripts/capped-runner.sh",
                        "scripts/d.sh",
                        "scripts/g.sh",
                        "scripts/h.sh",
                        "scripts/i.sh",
                        "scripts/j.sh",
                        "scripts/k.sh",
                    ]
                    .map(str::to_owned)
                )),
                Err("unclosed array, expected `]`".to_owned()),
            ]
        );
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        /// A word written around a path: what comes before it, the path, and what comes after,
        /// each with whether the path is still found there.
        fn word() -> impl Strategy<Value = (String, Option<String>)> {
            let before = prop::sample::select(vec![
                ("", true),
                ("/w/", true),
                ("$root/", true),
                ("sub/", true),
                ("\"", true),
                ("(", true),
                ("x", false),
            ]);
            let path = prop::sample::select(vec![
                ("scripts/a.sh", true),
                ("scripts/b-c.sh", true),
                ("scripts/sub/d.sh", false),
                ("scripts/.sh", false),
                ("scripts/e.ts", false),
                ("other/f.sh", false),
                ("g.sh", false),
            ]);
            let after = prop::sample::select(vec![
                ("", true),
                ("::close", true),
                (",", true),
                (")", true),
                ("\"", true),
                (".bak", false),
            ]);
            (before, path, after).prop_map(|((b, b_ok), (p, p_ok), (a, a_ok))| {
                (
                    format!("{b}{p}{a}"),
                    (b_ok && p_ok && a_ok).then(|| p.to_owned()),
                )
            })
        }

        /// A guard file's text built of tables whose strings, as a value, in an array or as a
        /// key, hold such words, under a comment naming another script; and the scripts in it.
        fn guard_text() -> impl Strategy<Value = (String, BTreeSet<String>)> {
            let separator = prop::sample::select(vec![" ", ", ", "\t", "::", " | "]);
            let string = prop::collection::vec((word(), separator), 1..4);
            prop::collection::vec((string, 0..3_u8), 1..5).prop_map(|tables| {
                let mut sections = Vec::new();
                let mut named = BTreeSet::new();
                for (at, (words, place)) in tables.into_iter().enumerate() {
                    let mut string = String::new();
                    for ((word, found), separator) in words {
                        string.push_str(&word);
                        string.push_str(separator);
                        named.extend(found);
                    }
                    let line = match place {
                        0 => format!("v = '{string}'"),
                        1 => format!("v = ['{string}', '--']"),
                        _ => format!("'{string}' = 1"),
                    };
                    sections.push(format!("[t{at}]\n{line}\n"));
                }
                (
                    format!("# scripts/z.sh\nn = 1\n{}", sections.concat()),
                    named,
                )
            })
        }

        proptest! {
            // Wherever a guard file writes a script, as a value, in an array or as a key, and
            // whatever stands around it, it is found; nothing else is, nor a comment's.
            #[test]
            fn finds_each_script_a_guard_file_names_and_nothing_else(
                (text, named) in guard_text(),
            ) {
                prop_assert_eq!(scripts_named(&text), Ok(named), "{}", text);
            }

            // A guard file is whatever the branch holds at HEAD: no text makes reading it panic,
            // text that isn't TOML refuses every script, and what it finds is only ever a
            // top-level script.
            #[test]
            fn any_guard_text_names_only_top_level_scripts_and_refuses_all_unless_it_is_toml(
                text in any::<String>(),
            ) {
                match scripts_named(&text) {
                    Ok(found) => {
                        prop_assert!(text.parse::<toml::Table>().is_ok(), "{text:?}");
                        prop_assert!(
                            found.iter().all(|path| script_name(path).is_some()),
                            "{found:?}"
                        );
                    }
                    Err(_) => prop_assert!(text.parse::<toml::Table>().is_err(), "{text:?}"),
                }
            }
        }
    }

    #[test]
    fn the_repository_s_cargo_config_and_signal_list_keep_its_test_runner_script_from_any_break() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut named = BTreeSet::new();
        for (file, _) in SCRIPT_GUARDS {
            if let Ok(text) = fs::read_to_string(root.join(file)) {
                named.extend(scripts_named(&text).unwrap());
            }
        }
        assert_eq!(
            named,
            BTreeSet::from(["scripts/capped-runner.sh".to_owned()])
        );
    }

    #[test]
    fn takes_a_change_of_a_shell_script_s_whole_line_comment_for_no_change_of_code() {
        const PATH: &str = "scripts/x.sh";
        let head = "#!/bin/sh\n# what it does\nset -u\nacquire\n  # the read\nread_inputs\n";
        let sourced = "# sourced, not run\nset -u\n";
        let differs =
            |head: &str, from: &str, to: &str| code_differs(PATH, head, &head.replace(from, to));
        assert_eq!(
            [
                differs(head, "what it does", "what it did"),
                differs(head, "the read", "a read"),
                differs(
                    head,
                    "acquire\n  # the read\nread_inputs",
                    "read_inputs\nacquire"
                ),
                differs(head, "#!/bin/sh", "#!/bin/bash"),
                differs(head, "set -u", "set  -u"),
                differs(sourced, "not run", "never run"),
            ],
            [false, false, true, true, false, false]
        );
    }
}
