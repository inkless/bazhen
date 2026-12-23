//! The branch's guards and controls: each break checked before any test runs, then, for the
//! surviving tests a guard names and the INVALID ones a control names, applied alone in the
//! worktree on HEAD, reset in between. A web test reverting gave no verdict joins the run at HEAD
//! that comes before the breaks, and is judged by it.
//!
//! The files a break leaves signalling don't join a check of whether the run may judge here,
//! since the rail runs only in the sandbox, where it always may.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use bazhen_rails::Env;

use super::workspace_packages;
use super::{
    BuildPlan, Built, Reached, Repo, Runs, Whose, build_binaries, build_planned, copy_replacing,
    fresh_name, generate_shadow, head_files, head_readers, in_projects, refused, reverted_paths,
    tmp_dir,
};
use crate::binaries::{SHADOW, profile_of};
use crate::calls::Reader;
use crate::changes::{Change, is_revertible, is_web_test};
use crate::guards::{
    BreakKind, BreakPlan, broken_path_refusal, numstat_paths, reshapes, unapplied,
};
use crate::new_tests::unparsed_in;
use crate::related::{imported_scripts, related_reverts};
use crate::report::{Cases, Outcome, Report, Span};
use crate::rust_half::{Unjudged, WORKTREE_PREFIX, git, isolated};
use crate::text::{clipped, printable};
use crate::verdicts::Judged;

/// The folder the workspace's crates are under.
const CRATES: &str = "crates/";
/// The folder of a scratch index starts so.
const GUARD_INDEX_PREFIX: &str = "bz-falsify-guard-";
/// Where in the worktree a copy of each of HEAD's binaries is kept, to be put back after a break
/// that rebuilt it.
const SAVED_BINARIES: &str = "target/falsify-head";

/// What a git call that may fail came to: its stdout, or what it said on stderr.
type Said = Result<String, String>;

/// `git` with `input` on its stdin, in `dir`, with `env` as it is. A failure is what git said; a
/// signal that killed it, or one that couldn't start, ends the run.
fn git_with(args: &[&str], dir: &Path, env: &Env, input: Option<&str>) -> Result<Said, Unjudged> {
    let mut child = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_clear()
        .envs(env)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdin = child.stdin.take();
    let out = thread::scope(|s| {
        // Written beside the read, so neither pipe fills while git waits on the other.
        let writer = s.spawn(move || match (stdin, input) {
            (Some(mut w), Some(text)) => w.write_all(text.as_bytes()),
            _ => Ok(()),
        });
        let out = child.wait_with_output();
        let wrote = writer
            .join()
            .map_err(|_| io::Error::other("writing git's input panicked"))?;
        // A git that stopped reading has failed, and says why.
        match wrote {
            Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e),
            _ => out,
        }
    })?;
    if let Some(signal) = out.status.signal() {
        return Err(refused(format!(
            "falsify: git {} was killed by signal {signal}",
            args.join(" ")
        )));
    }
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    Ok(if out.status.success() {
        Ok(text(&out.stdout))
    } else {
        Err(text(&out.stderr).trim().to_owned())
    })
}

/// `said`, or the run ends on what git said when it failed.
fn surely(args: &[&str], said: Said) -> Result<String, Unjudged> {
    said.map_err(|e| refused(format!("falsify: git {} failed: {e}", args.join(" "))))
}

/// `git` in falsify's worktree `dir`, and nowhere else: before every call, the top level git
/// finds there must be `dir`, a folder falsify made under the temp dir. A reset or apply that
/// reached the developer's checkout would destroy their uncommitted work.
fn worktree_git(
    dir: &Path,
    env: &Env,
    args: &[&str],
    input: Option<&str>,
) -> Result<Said, Unjudged> {
    let top = fs::canonicalize(git(&["rev-parse", "--show-toplevel"], dir, env)?.trim())?;
    let tmp = fs::canonicalize(tmp_dir(env))?;
    let ours = fs::canonicalize(dir).is_ok_and(|d| d == top)
        && top
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(WORKTREE_PREFIX))
        && top.parent() == Some(tmp.as_path());
    if !ours {
        return Err(refused(format!(
            "falsify: refusing to run git {} outside its worktree, in {}",
            args.first().copied().unwrap_or_default(),
            top.display()
        )));
    }
    git_with(args, dir, &isolated(env), input)
}

/// An index of falsify's own, in a folder it made under the temp dir, removed when dropped.
struct ScratchIndex {
    folder: PathBuf,
    index: PathBuf,
}

impl ScratchIndex {
    fn new(env: &Env) -> Result<Self, Unjudged> {
        let folder = tmp_dir(env).join(fresh_name(GUARD_INDEX_PREFIX));
        fs::create_dir(&folder)?;
        Ok(Self {
            index: folder.join("index"),
            folder,
        })
    }

    /// `git` on this index. `isolated` strips `GIT_INDEX_FILE`, so without it a `read-tree` would
    /// replace the developer's index and an `apply --cached` stage a break there. Refuses any
    /// index that isn't in a folder falsify made under the temp dir, or is the checkout's own.
    fn git(&self, repo: &Repo<'_>, args: &[&str], input: Option<&str>) -> Result<Said, Unjudged> {
        let own = repo
            .top
            .join(repo.git(&["rev-parse", "--git-path", "index"])?.trim());
        let real = |p: &Path| fs::canonicalize(p).ok();
        let folder = real(&self.folder);
        let safe = self.index.is_absolute()
            && self.index.parent() == Some(self.folder.as_path())
            && self
                .folder
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(GUARD_INDEX_PREFIX))
            && folder.is_some()
            && folder.as_deref().and_then(Path::parent) == real(&tmp_dir(&repo.env)).as_deref()
            && self.index != own
            && own.parent().and_then(real) != folder;
        if !safe {
            return Err(refused(format!(
                "falsify: refusing to use {} as a scratch index",
                self.index.display()
            )));
        }
        let mut env = isolated(&repo.env);
        env.insert("GIT_INDEX_FILE".into(), self.index.clone().into_os_string());
        git_with(args, &repo.top, &env, input)
    }
}

impl Drop for ScratchIndex {
    fn drop(&mut self) {
        // A folder it can't delete holds only an index, under the temp dir.
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// The files a break modifies, as `git apply` reads it without applying it, or why it may not be
/// a break: it doesn't read as a patch, or it does more than modify text.
fn break_paths(repo: &Repo<'_>, patch: &str) -> Result<Result<Vec<String>, String>, Unjudged> {
    let env = isolated(&repo.env);
    let apply = |flags: &[&str]| {
        let mut args = vec!["apply", "--recount"];
        args.extend(flags);
        args.push("-");
        git_with(&args, &repo.top, &env, Some(patch))
    };
    let (Ok(numstat), Ok(summary)) = (apply(&["--numstat", "-z"])?, apply(&["--summary"])?) else {
        return Ok(Err("doesn't read as a patch".to_owned()));
    };
    Ok(match numstat_paths(&numstat) {
        Some(paths) if !reshapes(&summary) => Ok(paths),
        _ => Err(
            "must only modify text: it may not create, delete, rename or copy a file, change \
                  a mode, or be binary"
                .to_owned(),
        ),
    })
}

/// Checks each break before anything runs: it must modify text only, of files each test it names
/// may have broken for its kind and not its support or a test file, apply to HEAD and change code,
/// and its test must not be written with `.fails`. A guard may break the reverted source the test
/// imports directly, a control any source it imports directly at HEAD and any TypeScript or
/// JavaScript file at HEAD it imports by a relative path, wherever it lives. Either may break the
/// Rust under `crates/` for a test that names a binary in `reached`: until HEAD's binaries are
/// built, what each was built from isn't known, and `outside_built` holds the break to it then.
/// Neither may break Rust for a test that reads the protocol's shadow (`shadow_refusal`). Each
/// test it can't run for is refused, with the first reason.
pub(super) fn check_plans(
    repo: &Repo<'_>,
    reader: &dyn Reader,
    plans: &mut [BreakPlan],
    reverts: &[Change],
    reached: &Reached,
) -> Result<(), Unjudged> {
    if plans.is_empty() {
        return Ok(());
    }
    let reverted = reverted_paths(reverts);
    let files_at_head: BTreeSet<String> = if plans.iter().any(|p| p.kind == BreakKind::Control) {
        head_files(repo)?.into_iter().collect()
    } else {
        BTreeSet::new()
    };
    let source_at_head: Vec<String> = files_at_head
        .iter()
        .filter(|p| is_revertible(p) || p.starts_with(CRATES))
        .cloned()
        .collect();
    let packages = workspace_packages(&repo.top);
    let readers = head_readers(repo, reader)?;
    let at_head = |path: &str| repo.text_at(&repo.head, path).unwrap_or_default();
    for plan in plans.iter_mut() {
        let short = plan.short().to_owned();
        if plan.patch.is_empty() {
            plan.refuse_all(&format!("commit {short} holds no ```diff block"));
            continue;
        }
        let paths = match break_paths(repo, &plan.patch)? {
            Ok(paths) => paths,
            Err(why) => {
                plan.refuse_all(&format!("the break in {short} {why}"));
                continue;
            }
        };
        plan.paths.clone_from(&paths);
        let breakable = match plan.kind {
            BreakKind::Guard => &reverted,
            BreakKind::Control => &source_at_head,
        };
        for t in plan.tests.clone() {
            let source = at_head(&t.file);
            let rust: Vec<String> = if reached.direct(&t.file).is_empty() {
                Vec::new()
            } else {
                breakable
                    .iter()
                    .filter(|p| p.starts_with(CRATES))
                    .cloned()
                    .collect()
            };
            let refs = reader.refs(&t.file, &source)?;
            let mut related = related_reverts(&refs, breakable, &packages, &rust, &readers);
            if plan.kind == BreakKind::Control {
                related.extend(imported_scripts(&refs, &files_at_head));
            }
            let reads_shadow = reached.reads_shadow(&t.file);
            let refusal = |p: &String| {
                shadow_refusal(p, reads_shadow)
                    .or_else(|| broken_path_refusal(p, &t.file, &related, plan.kind))
            };
            if let Some(why) = paths.iter().find_map(refusal) {
                plan.refuse(&t, format!("the break in {short}: {why}"));
            } else if reader.fails_test(&source, &t.title)? {
                plan.refuse(
                    &t,
                    "it is written with .fails, which inverts its result".to_owned(),
                );
            }
        }
        let scratch = ScratchIndex::new(&repo.env)?;
        let read_tree = ["read-tree", repo.head.as_str()];
        surely(&read_tree, scratch.git(repo, &read_tree, None)?)?;
        let apply = ["apply", "--cached", "--recount", "-"];
        if let Err(said) = scratch.git(repo, &apply, Some(&plan.patch))? {
            plan.refuse_all(&format!("the break in {short} {}", unapplied(&said)));
            continue;
        }
        let mut changed = false;
        for path in &paths {
            let show = ["show".to_owned(), format!(":{path}")];
            let show: Vec<&str> = show.iter().map(String::as_str).collect();
            let broken = surely(&show, scratch.git(repo, &show, None)?)?;
            if reader.changes_code(&at_head(path), &broken)? {
                changed = true;
                break;
            }
        }
        if !changed {
            plan.refuse_all(&format!(
                "the break in {short} changes no code, only comments or layout"
            ));
        }
    }
    repo.checked(())
}

/// The breaks a test failed under, each by its commit with what failed it: `Some` for a test
/// that runs at HEAD, beside it in `results`, until HEAD's run leaves it no breaks to run.
type Under = Option<Vec<(String, Option<String>)>>;

/// Whether `r` is a web test reverting gave no verdict, which HEAD's run judges: it has no breaks,
/// as its `Control:` lines are set aside.
fn judged_at_head(r: &Judged) -> bool {
    r.outcome == Outcome::Invalid && is_web_test(&r.test.file)
}

/// The verdict HEAD's run, `at_head`, gives `r`, a web test it judges: UNJUDGED when it passes
/// there, else it stays INVALID and is told why. One whose title falsify couldn't read passes
/// when every test of its file does. `unreported` holds why a file's run left no report.
fn by_head(
    r: &mut Judged,
    at_head: &Report,
    spans: &[Span],
    unreported: &BTreeMap<String, String>,
) {
    let (file, title) = (&r.test.file, &r.test.title);
    let cases = at_head.cases(file, title, spans);
    let passed = if *title == unparsed_in(file) {
        at_head.file_passed(file)
    } else {
        cases.as_ref().is_some_and(Cases::passed)
    };
    if passed {
        r.outcome = Outcome::Unjudged;
        return;
    }
    let why = at_head
        .failure_line(file, title, spans)
        .or_else(|| {
            unreported
                .get(file)
                .map(|why| format!("no report from {why}"))
        })
        .unwrap_or_else(|| {
            if cases.is_some() {
                "it was skipped, or didn't finish".to_owned()
            } else {
                "the run has no result of it".to_owned()
            }
        });
    r.at_head = Some(why);
}

/// Whether `r`'s breaks run: it survived and a guard names it, or it is INVALID and a control
/// names it. A test matched by name (`ByName`) is controlled by a line naming it, and its control
/// doesn't run. One whose breaks can't run is told why.
fn runs_breaks(r: &mut Judged, plans: &[BreakPlan], reached: &Reached) -> bool {
    let kind = match r.outcome {
        Outcome::Survived => BreakKind::Guard,
        Outcome::Invalid => BreakKind::Control,
        Outcome::Killed
        | Outcome::Guarded
        | Outcome::Ported
        | Outcome::Moved
        | Outcome::Controlled
        | Outcome::Unjudged => return false,
    };
    let on: Vec<&BreakPlan> = plans
        .iter()
        .filter(|p| p.kind == kind && p.tests.contains(&r.test))
        .collect();
    if on.is_empty() || (kind == BreakKind::Control && reached.by_name(&r.test).is_some()) {
        return false;
    }
    r.break_kind = Some(kind);
    if let Some(why) = on.iter().find_map(|p| p.refusals.get(&r.test)) {
        r.unheld = Some(why.clone());
    } else if kind == BreakKind::Control && r.test.title == unparsed_in(&r.test.file) {
        r.unheld = Some("falsify couldn't read its title, so it can't find its result".to_owned());
    } else {
        return true;
    }
    false
}

/// Whether `r`'s breaks still run once HEAD's run, which has results of it if `found`, and passed
/// every one if `passed`, is in. A test HEAD has none of, or doesn't pass, is told so.
fn after_head(r: &mut Judged, found: bool, passed: bool) -> bool {
    if !found {
        r.unheld = Some("HEAD's run has no result of it, so no break can show it fail".to_owned());
    } else if !passed {
        r.unheld = Some(
            "it doesn't pass at HEAD without a break, so a break failing it shows nothing"
                .to_owned(),
        );
    }
    passed
}

/// Why a break of `path` can't run for a test that reads the protocol's shadow, if it can't: it is
/// Rust, and the shadow is generated from HEAD's Rust once, before the breaks run, by a step
/// that refuses Rust out of step with the committed schema.
fn shadow_refusal(path: &str, reads_shadow: bool) -> Option<String> {
    (reads_shadow && path.starts_with(CRATES)).then(|| {
        format!(
            "{path} is Rust, and the test reads {SHADOW}, which falsify generates from HEAD's \
             Rust once, before the breaks run, so under a break of Rust the test would still \
             read HEAD's. Break the TypeScript it reads instead, such as the generated zod under \
             packages/protocol/src/gen/"
        )
    })
}

/// Why `plan`'s break can't run for a test that names the binaries `direct`, once HEAD's are
/// `built`: it changes a file under `crates/` that none of them was built from at HEAD, which
/// `check_plans` let it break before it knew.
fn outside_built(plan: &BreakPlan, direct: &[String], built: &Built) -> Option<String> {
    let inputs: Vec<&String> = direct
        .iter()
        .filter_map(|b| built.get(b))
        .flatten()
        .collect();
    let path = plan
        .paths
        .iter()
        .find(|p| p.starts_with(CRATES) && !inputs.contains(p))?;
    Some(format!(
        "the break in {}: {path} isn't Rust a binary the test names is built from at HEAD",
        plan.short()
    ))
}

/// The binaries of HEAD's `built` that a break of `paths` changes the Rust of, and so must be
/// rebuilt before its run: every one built from one of `paths`, whichever test reaches it, so no
/// run sees one binary built under the break beside another built without it.
fn rebuilt_by(paths: &[String], built: &Built) -> Vec<String> {
    built
        .iter()
        .filter(|(_, inputs)| inputs.iter().any(|input| paths.contains(input)))
        .map(|(binary, _)| binary.clone())
        .collect()
}

/// Rebuilds HEAD's binaries in the worktree under the break in `short`, when it changes the Rust of
/// `rebuilt`, or says why they don't build: what fails the build fails no other break. Every one
/// is rebuilt, with the packages and binaries HEAD's build named, so cargo unifies each crate's
/// features as it did there; those the break doesn't reach come back as they were.
fn rebuild(
    runs: &Runs<'_>,
    binaries: &HeadBinaries,
    rebuilt: &[String],
    short: &str,
) -> Result<Option<String>, Unjudged> {
    if rebuilt.is_empty() {
        return Ok(None);
    }
    Ok(
        build_planned(runs.repo, runs.dir, &binaries.plan, Whose::Head)?
            .err()
            .map(|unbuilt| {
                let paths: Vec<String> = rebuilt.iter().map(|b| format!("target/{b}")).collect();
                format!(
                    "{} doesn't build under the break in {short}: {}",
                    paths.join(", "),
                    unbuilt.cause
                )
            }),
    )
}

/// HEAD's binaries in the worktree, as built for the breaks, with a copy of each kept aside.
struct HeadBinaries {
    /// Each one, as `<profile>/<name>`, and the files it was built from.
    built: Built,
    /// What HEAD's build asked cargo for, which a rebuild asks again.
    plan: BuildPlan,
    /// The worktree's target folder, where the tests run them.
    target: PathBuf,
    /// Where the copies are kept.
    saved: PathBuf,
}

impl HeadBinaries {
    /// Builds each binary a test of `results` whose breaks run (`unders`) reaches, in the
    /// worktree at HEAD, and keeps a copy of each. First it removes each of `base`'s, which the
    /// revert run left in the worktree: a reset leaves ignored files, so a test that runs one HEAD
    /// doesn't build would run the base's.
    fn build(
        runs: &Runs<'_>,
        results: &[Judged],
        unders: &[Under],
        (reached, base): (&Reached, &Built),
    ) -> Result<Self, Unjudged> {
        let target = runs.dir.join("target");
        for binary in base.keys() {
            if let Err(e) = fs::remove_file(target.join(binary))
                && e.kind() != io::ErrorKind::NotFound
            {
                return Err(refused(format!(
                    "falsify: couldn't remove the base's {} from the worktree before HEAD's run, \
                     so a test that runs it would run the base's: {e}",
                    target.join(binary).display()
                )));
            }
        }
        let mut wanted: Vec<String> = Vec::new();
        for (r, _) in results.iter().zip(unders).filter(|(_, u)| u.is_some()) {
            for binary in reached.reached_from(&r.test.file) {
                if profile_of(binary).is_some() && !wanted.contains(binary) {
                    wanted.push(binary.clone());
                }
            }
        }
        let (built, plan) = if wanted.is_empty() {
            (Built::new(), BuildPlan::default())
        } else {
            build_binaries(runs.repo, runs.dir, &wanted, Whose::Head)?
        };
        let binaries = Self {
            built,
            plan,
            target,
            saved: runs.dir.join(SAVED_BINARIES),
        };
        copy_binaries(&binaries.target, &binaries.saved, binaries.built.keys())?;
        Ok(binaries)
    }

    /// Tells each test of `results` whose breaks run (`unders`) why one of `plans` can't run for
    /// it (`outside_built`), and runs none of its breaks, as `runs_breaks` leaves such a test.
    fn refuse_outside(
        &self,
        results: &mut [Judged],
        unders: &mut [Under],
        plans: &[BreakPlan],
        reached: &Reached,
    ) {
        for (r, u) in results.iter_mut().zip(unders.iter_mut()) {
            let direct = reached.direct(&r.test.file);
            let why = plans
                .iter()
                .filter(|p| r.break_kind == Some(p.kind) && p.tests.contains(&r.test))
                .find_map(|p| outside_built(p, direct, &self.built));
            if let Some(why) = why.filter(|_| u.is_some()) {
                r.unheld.get_or_insert(why);
                *u = None;
            }
        }
    }

    /// Puts HEAD's copy of each one back where the tests run it, once a break rebuilt them:
    /// `rebuild` builds them all, and copies each it built.
    fn restore(&self, rebuilt: &[String]) -> io::Result<()> {
        if rebuilt.is_empty() {
            return Ok(());
        }
        copy_binaries(&self.saved, &self.target, self.built.keys())
    }
}

/// Copies each of `binaries` (`<profile>/<name>`) from the folder `from` to the folder `to`.
fn copy_binaries<'a>(
    from: &Path,
    to: &Path,
    binaries: impl IntoIterator<Item = &'a String>,
) -> io::Result<()> {
    for binary in binaries {
        copy_replacing(&from.join(binary), &to.join(binary))?;
    }
    Ok(())
}

/// What `broken`, the report of a run under the break in `short`, says of `r`, whose results it
/// places on `spans`: every case failing on an assertion of its own joins `under`, and anything
/// else is why its break doesn't hold. A case is named as vitest titled it, made printable on one
/// line, since its title holds whatever values the test gave it.
fn under_break(
    broken: &Report,
    short: &str,
    r: &mut Judged,
    spans: &[Span],
    under: &mut Vec<(String, Option<String>)>,
) {
    let (file, title) = (r.test.file.as_str(), r.test.title.as_str());
    let cases = broken.cases(file, title, spans);
    let outcome = cases.as_ref().map_or(Outcome::Invalid, Cases::outcome);
    if outcome == Outcome::Killed && cases.as_ref().is_some_and(|c| c.on_own_assertions(file)) {
        under.push((short.to_owned(), broken.failure_line(file, title, spans)));
        return;
    }
    let passing = cases.as_ref().and_then(|c| c.passing());
    let why = match (outcome, passing) {
        (Outcome::Survived, Some(case)) => {
            let case = clipped(&printable(case).replace('\n', " "));
            format!("its case \"{case}\" passes under the break in {short}")
        }
        (Outcome::Survived, None) => format!("it passes under the break in {short}"),
        (Outcome::Killed, _) => {
            format!("it fails under the break in {short}, but not on an assertion of its own")
        }
        (
            Outcome::Invalid
            | Outcome::Guarded
            | Outcome::Ported
            | Outcome::Moved
            | Outcome::Controlled
            | Outcome::Unjudged,
            _,
        ) => {
            format!("it has no pass or fail under the break in {short} (a timeout, or no result)")
        }
    };
    r.unheld.get_or_insert(why);
}

/// Reads HEAD's run, its report and why a file's run left none, for each test it ran: it is the
/// verdict of a web test, and lets the breaks run of any other test it passes.
fn settle_at_head(
    results: &mut [Judged],
    unders: &mut [Under],
    (at_head, unreported): (&Report, &BTreeMap<String, String>),
    reached: &Reached,
) {
    for (r, u) in results.iter_mut().zip(unders) {
        if judged_at_head(r) {
            by_head(r, at_head, reached.spans(&r.test), unreported);
            *u = None;
            continue;
        }
        let cases = at_head.cases(&r.test.file, &r.test.title, reached.spans(&r.test));
        let passed = cases.as_ref().is_some_and(Cases::passed);
        if u.is_some() && !after_head(r, cases.is_some(), passed) {
            *u = None;
        }
    }
}

/// Runs the breaks of each test of `results` that `runs_breaks` takes: HEAD must pass it, and each
/// break of its kind that names it must fail it on an assertion of its own, each break alone on
/// HEAD, reset in between. Before HEAD's run, the `base`'s binaries are removed from the worktree,
/// and the binaries those tests reach are built from HEAD's Rust, and a copy of each kept: a break
/// that changes the Rust of any of them rebuilds them all before its run, and HEAD's copies are
/// put back after. When one of those tests reads the protocol's shadow, HEAD's is generated too. A test that holds is GUARDED, or CONTROLLED; one that doesn't is told why.
/// A web test reverting gave no verdict runs at HEAD alone, which judges it. The
/// files the runs leave are tagged `guard-head-` and `guard-<n>-` for both kinds.
pub(super) fn run_breaks(
    runs: &Runs<'_>,
    plans: &[BreakPlan],
    results: &mut [Judged],
    (reached, base): (&Reached, &Built),
    projects: &[(String, Vec<String>)],
) -> Result<(), Unjudged> {
    let (repo, dir) = (runs.repo, runs.dir);
    let mut unders: Vec<Under> = results
        .iter_mut()
        .map(|r| (judged_at_head(r) || runs_breaks(r, plans, reached)).then(Vec::new))
        .collect();
    // The projects each of the tests whose breaks run that `pick` takes runs in, as `vitest list`
    // named them.
    let runs_of = |results: &[Judged], unders: &[Under], pick: &dyn Fn(&Judged) -> bool| {
        let files: BTreeSet<&str> = results
            .iter()
            .zip(unders)
            .filter(|(r, u)| u.is_some() && pick(r))
            .map(|(r, _)| r.test.file.as_str())
            .collect();
        in_projects(projects, &|file| files.contains(file))
    };
    let head_runs = runs_of(results, &unders, &|_| true);
    if unders.iter().all(Option::is_none) {
        return Ok(());
    }
    let reset_args = ["reset", "--quiet", "--hard", repo.head.as_str()];
    let reset = || {
        surely(
            &reset_args,
            worktree_git(dir, &repo.env, &reset_args, None)?,
        )
    };
    reset()?;
    let binaries = HeadBinaries::build(runs, results, &unders, (reached, base))?;
    // A reset leaves the shadow the revert run read, which is the base's.
    let shadow_read = results
        .iter()
        .zip(&unders)
        .any(|(r, u)| u.is_some() && reached.reads_shadow(&r.test.file));
    if shadow_read {
        generate_shadow(repo, dir, Whose::Head)?;
    }
    binaries.refuse_outside(results, &mut unders, plans, reached);
    let (at_head, unreported) = runs.run_projects(&head_runs, "guard-head-", " at HEAD")?;
    // What HEAD's run left in the worktree mustn't be under the first break.
    reset()?;
    settle_at_head(results, &mut unders, (&at_head, &unreported), reached);
    for (index, plan) in plans.iter().enumerate() {
        let of_plan = |r: &Judged| r.break_kind == Some(plan.kind) && plan.tests.contains(&r.test);
        let broken_runs = runs_of(results, &unders, &of_plan);
        if broken_runs.is_empty() {
            continue;
        }
        let short = plan.short();
        let rebuilt = rebuilt_by(&plan.paths, &binaries.built);
        let named = results
            .iter_mut()
            .zip(unders.iter_mut())
            .filter_map(|(r, u)| Some((r, u.as_mut()?)))
            .filter(|(r, _)| of_plan(r));
        let apply = ["apply", "--recount", "-"];
        if worktree_git(dir, &repo.env, &apply, Some(&plan.patch))?.is_err() {
            for (r, _) in named {
                r.unheld.get_or_insert_with(|| {
                    format!("the break in {short} doesn't apply in the worktree")
                });
            }
            continue;
        }
        if let Some(why) = rebuild(runs, &binaries, &rebuilt, short)? {
            reset()?;
            binaries.restore(&rebuilt)?;
            for (r, _) in named {
                r.unheld.get_or_insert_with(|| why.clone());
            }
            continue;
        }
        let ran = runs.run_projects(
            &broken_runs,
            &format!("guard-{index}-"),
            &format!(" under the break in {short}"),
        );
        reset()?;
        binaries.restore(&rebuilt)?;
        let (broken, _) = ran?;
        for (r, under) in named {
            let spans = reached.spans(&r.test);
            under_break(&broken, short, r, spans, under);
        }
    }
    for (r, u) in results.iter_mut().zip(unders) {
        if let Some(by) = u.filter(|by| !by.is_empty())
            && r.unheld.is_none()
        {
            r.outcome = match r.break_kind {
                Some(BreakKind::Control) => Outcome::Controlled,
                _ => Outcome::Guarded,
            };
            r.broken_by = by;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_tests::TestRef;
    use crate::report::{Assertion, Suite};

    /// An INVALID test a control names, whose break runs.
    fn named() -> Judged {
        Judged {
            break_kind: Some(BreakKind::Control),
            ..Judged::new(TestRef::new("a.test.ts", "caps"), Outcome::Invalid)
        }
    }

    /// HEAD's `release/cli`, built from its main and manifest, and `release/peer`, from its own.
    fn built() -> Built {
        let of = |files: &[&str]| files.iter().map(|f| (*f).to_owned()).collect();
        [
            (
                "release/cli".to_owned(),
                of(&["crates/cli/src/main.rs", "crates/cli/Cargo.toml"]),
            ),
            (
                "release/peer".to_owned(),
                of(&["crates/peer/src/main.rs", "crates/peer/Cargo.toml"]),
            ),
        ]
        .into()
    }

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|p| (*p).to_owned()).collect()
    }

    /// A case vitest placed on line 3 of `a.test.ts`: failed on an assertion at `frame`, or passed.
    fn case(title: &str, failed: bool, frame: &str) -> Assertion {
        Assertion {
            title: title.to_owned(),
            status: (if failed { "failed" } else { "passed" }).to_owned(),
            outcome: if failed {
                Outcome::Killed
            } else {
                Outcome::Survived
            },
            failure_line: failed.then(|| "AssertionError: no".to_owned()),
            assertion_frames: if failed {
                vec![Some(frame.to_owned())]
            } else {
                Vec::new()
            },
            line: Some(3),
        }
    }

    #[test]
    fn holds_a_break_only_where_every_case_of_the_test_fails_on_an_assertion_of_its_own() {
        let own = "/w/a.test.ts";
        let under = |tests: Vec<Assertion>| {
            let broken = Report {
                suites: vec![Suite {
                    name: own.to_owned(),
                    message_line: None,
                    tests,
                }],
            };
            let mut r = named();
            let mut under = Vec::new();
            under_break(&broken, "x.ts", &mut r, &[[3, 3]], &mut under);
            (under, r.unheld)
        };
        let held = vec![("x.ts".to_owned(), Some("AssertionError: no".to_owned()))];
        assert_eq!(
            [
                under(vec![case("caps 1", true, own), case("caps 2", true, own)]),
                under(vec![case("caps 1", true, own), case("caps 2", false, own)]),
                under(vec![
                    case("caps 1", true, own),
                    case("caps 2", true, "/w/x.ts")
                ]),
                under(Vec::new()),
                under(vec![
                    case("caps 1", true, own),
                    case("caps \u{1b}[31m2\nnext", false, own)
                ]),
            ],
            [
                (held, None),
                (
                    Vec::new(),
                    Some("its case \"caps 2\" passes under the break in x.ts".to_owned())
                ),
                (
                    Vec::new(),
                    Some(
                        "it fails under the break in x.ts, but not on an assertion of its own"
                            .to_owned()
                    )
                ),
                (
                    Vec::new(),
                    Some(
                        "it has no pass or fail under the break in x.ts (a timeout, or no result)"
                            .to_owned()
                    )
                ),
                (
                    Vec::new(),
                    Some("its case \"caps 2 next\" passes under the break in x.ts".to_owned())
                ),
            ]
        );
    }

    #[test]
    fn refuses_a_break_of_rust_only_for_a_test_that_reads_the_shadow() {
        let refused = |path: &str, reads: bool| shadow_refusal(path, reads).is_some();
        assert_eq!(
            [
                refused("crates/bazhen-protocol/src/lib.rs", true),
                refused("crates/bazhen-protocol/src/lib.rs", false),
                refused("packages/protocol/src/gen/protocol.ts", true),
            ],
            [true, false, false]
        );
    }

    #[test]
    fn refuses_a_break_of_rust_none_of_the_binaries_the_test_names_was_built_from_at_head() {
        let plan = |changed: &[&str]| BreakPlan {
            commit: "0123456789abcdef".to_owned(),
            paths: paths(changed),
            ..BreakPlan::default()
        };
        let cli = ["release/cli".to_owned()];
        assert_eq!(
            [
                outside_built(
                    &plan(&["packages/a/src/x.ts", "crates/cli/src/main.rs"]),
                    &cli,
                    &built()
                ),
                outside_built(&plan(&["crates/peer/src/main.rs"]), &cli, &built()),
                outside_built(&plan(&["crates/cli/src/main.rs"]), &[], &built()),
            ],
            [
                None,
                Some(
                    "the break in 0123456789ab: crates/peer/src/main.rs isn't Rust a binary the \
                     test names is built from at HEAD"
                        .to_owned()
                ),
                Some(
                    "the break in 0123456789ab: crates/cli/src/main.rs isn't Rust a binary the \
                     test names is built from at HEAD"
                        .to_owned()
                ),
            ]
        );
    }

    #[test]
    fn rebuilds_every_binary_of_head_s_build_the_break_changes_the_rust_of_whatever_test_reaches_it()
     {
        let (cli, peer) = ("release/cli".to_owned(), "release/peer".to_owned());
        assert_eq!(
            [
                rebuilt_by(&paths(&["crates/cli/Cargo.toml"]), &built()),
                rebuilt_by(
                    &paths(&["crates/peer/src/main.rs", "crates/cli/src/main.rs"]),
                    &built()
                ),
                rebuilt_by(&paths(&["packages/a/src/x.ts"]), &built()),
            ],
            [vec![cli.clone()], vec![cli, peer], vec![]]
        );
    }

    #[test]
    fn judges_a_web_test_by_head_s_run_unjudged_only_when_every_case_passes() {
        const FILE: &str = "apps/web/src/a.test.ts";
        let ran = |tests: Vec<Assertion>, message: Option<&str>| Report {
            suites: vec![Suite {
                name: format!("/w/{FILE}"),
                message_line: message.map(str::to_owned),
                tests,
            }],
        };
        let skipped = Assertion {
            status: "skipped".to_owned(),
            outcome: Outcome::Invalid,
            ..case("caps", false, FILE)
        };
        let judge = |title: &str, at_head: &Report, unreported: &[(&str, &str)]| {
            let mut r = Judged::new(TestRef::new(FILE, title), Outcome::Invalid);
            let unreported = unreported
                .iter()
                .map(|(file, why)| ((*file).to_owned(), (*why).to_owned()))
                .collect();
            by_head(&mut r, at_head, &[[3, 3]], &unreported);
            (r.outcome, r.at_head)
        };
        let one_fails = ran(
            vec![case("caps 1", false, FILE), case("caps 2", true, FILE)],
            None,
        );
        let passes = ran(vec![case("caps", false, FILE)], None);
        let invalid = |why: &str| (Outcome::Invalid, Some(why.to_owned()));
        let unread = unparsed_in(FILE);
        assert_eq!(
            [
                judge("caps", &passes, &[]),
                judge("caps", &one_fails, &[]),
                judge("caps", &ran(vec![skipped], None), &[]),
                judge("caps", &ran(vec![], Some("Error: boom")), &[]),
                judge(
                    "caps",
                    &Report::default(),
                    &[(FILE, "the unit run: it hung")]
                ),
                judge("caps", &Report::default(), &[]),
                judge(&unread, &passes, &[]),
                judge(&unread, &ran(vec![], None), &[]),
            ],
            [
                (Outcome::Unjudged, None),
                invalid("AssertionError: no"),
                invalid("it was skipped, or didn't finish"),
                invalid("Error: boom"),
                invalid("no report from the unit run: it hung"),
                invalid("the run has no result of it"),
                (Outcome::Unjudged, None),
                invalid("the run has no result of it"),
            ]
        );
    }

    #[test]
    fn leaves_to_head_s_run_only_a_web_test_reverting_gave_no_verdict() {
        let of =
            |file: &str, outcome| judged_at_head(&Judged::new(TestRef::new(file, "t"), outcome));
        assert_eq!(
            [
                of("apps/web/src/a.test.ts", Outcome::Invalid),
                of("apps/web/src/a.test.ts", Outcome::Survived),
                of("scripts/a.test.ts", Outcome::Invalid),
            ],
            [true, false, false]
        );
    }

    #[test]
    fn runs_a_test_s_breaks_only_once_head_has_results_of_it_and_passes_every_one() {
        let judged = [(true, true), (true, false), (false, false)].map(|(found, passed)| {
            let mut r = named();
            (after_head(&mut r, found, passed), r.unheld)
        });
        assert_eq!(
            judged,
            [
                (true, None),
                (
                    false,
                    Some(
                        "it doesn't pass at HEAD without a break, so a break failing it shows \
                         nothing"
                            .to_owned()
                    )
                ),
                (
                    false,
                    Some("HEAD's run has no result of it, so no break can show it fail".to_owned())
                ),
            ]
        );
    }
}
