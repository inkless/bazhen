//! The base's falsify, judging a branch that changes falsify: the falsify that judges a branch is
//! the branch's own, so a branch that weakens it could pass on the weakened check
//! (docs/standards/testing.md § Falsification). When the branch changes falsify, anything it runs,
//! or how it is run, `scripts/xtask.sh falsify --by-base --base <ref>` judges the branch with the
//! base's falsify as well. The files are the base's list and the branch's together, so a branch
//! can't shorten the list to skip this. CI runs it in a job of its own, beside
//! `make test-falsify`, and `make test-real ARGS=falsify` runs it after `make test-falsify`.
//!
//! The base's falsify runs from a worktree of the base, locked as falsify locks its own, so a run
//! killed before it could clean up is swept by the next falsify. Only a base with the rail can
//! judge: one from before it is refused, as no live base is.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use bazhen_rails::Env;

use crate::ledger::{self, Ledger};
use crate::rust_half::{
    INSTALL_ARGS, INSTALL_MODES, INSTALL_TIME, RUN_MEMORY, Unjudged, git, isolated, say,
    stop_on_signals, unless_stopped,
};
use crate::vitest_half::{Judging, fresh_dir, from_root, indented_tail};
use crate::worktrees::{Worktree, sweep_stale};

/// falsify's own files, which `--harness` lists: the rail's crates, the script that builds and
/// runs it, and the scripts it runs.
pub const HARNESS: [&str; 11] = [
    "crates/bazhen-falsify/",
    "crates/bazhen-host-guard/",
    "crates/bazhen-pid/",
    "crates/bazhen-rails/",
    "scripts/falsify-read.ts",
    "scripts/falsify-reporter.ts",
    "scripts/falsify-serve.ts",
    "scripts/is-main.ts",
    "scripts/standards-corpus-cases.ts",
    "scripts/test-calls.ts",
    "scripts/xtask.sh",
];

/// How CI and the container run falsify: a change to either is a change to falsify.
pub const RUNNERS: [&str; 10] = [
    ".github/workflows/ci.yml",
    "Makefile",
    "crates/bazhen-falsify/",
    "crates/bazhen-host-guard/",
    "crates/bazhen-pid/",
    "crates/bazhen-rails/",
    "crates/bazhen-test-real/",
    "package.json",
    "scripts/xtask.sh",
    "tests/real/Dockerfile",
];

/// Where the base's `scripts/xtask.sh` builds its falsify, which its `--harness` runs: the binary
/// a base shard leaves beside its ledger when the base's falsify has nothing to judge.
const BASE_BINARY: &str = "target/xtask/debug/bazhen-falsify";

/// The file whose presence in a tree says its falsify is the rail.
const RAIL_MANIFEST: &str = "crates/bazhen-falsify/Cargo.toml";

/// The files whose change has the base's falsify judge the branch: what the base's `--harness`
/// listed, one per line, what the branch's lists, and [`RUNNERS`], each once.
#[must_use]
pub fn watched_files(base_listed: &str, head_listed: &[&str]) -> Vec<String> {
    base_listed
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .chain(head_listed.iter().copied())
        .chain(RUNNERS)
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Says `line` on stdout, as falsify tells of what it judged.
fn tell(line: &str) {
    // Nothing is left to tell of a stdout that can't be written.
    let _ = writeln!(io::stdout(), "{line}");
}

/// Judges the branch checked out here with the base's falsify, from a worktree of the merge base
/// of `judging`'s base and HEAD, when the branch changes falsify; its exit code, or 0 when it
/// doesn't. A shard's `--shard` and `--ledger` go to the base's falsify, which judges that share
/// and leaves its ledger. When the base's falsify has nothing to judge, the shard leaves a ledger
/// saying so, with the base's falsify beside shard 1's, so the base half is gathered alike either
/// way, and by the base's falsify.
///
/// # Errors
///
/// git, the base's install or the base's falsify couldn't run, the base has no rail, or a
/// ledger couldn't be written.
pub fn judge_by_base(rail_root: &Path, env: &Env, judging: &Judging) -> Result<u8, Unjudged> {
    let Some(base) = judging.base.as_deref() else {
        return Err(Unjudged::Refused(
            "falsify: --by-base judges against a base: pass --base <ref>.".to_owned(),
        ));
    };
    stop_on_signals()?;
    let env = isolated(&from_root(env)?);
    let here = std::env::current_dir()?;
    let ledger_dir = judging.ledger.as_ref().map(|dir| here.join(dir));
    let top = PathBuf::from(git(&["rev-parse", "--show-toplevel"], &here, &env)?.trim_end());
    let Ok(merge_base) = git(&["merge-base", base, "HEAD"], &top, &env) else {
        say(&format!(
            "falsify: no merge base between HEAD and {base}. Pass --base <ref> naming the branch \
             this one is based on; in a shallow clone, fetch the full history first."
        ));
        return Ok(2);
    };
    let merge_base = merge_base.trim_end();
    sweep_stale(&top, &env)?;
    let worktree = Worktree::add(&top, &env, &fresh_dir(&env), merge_base)?;
    let dir = &worktree.dir;
    if !dir.join(RAIL_MANIFEST).is_file() {
        return Err(Unjudged::Refused(format!(
            "falsify: the base, {}, has no falsify rail ({RAIL_MANIFEST}), so its falsify can't \
             judge a branch that changes falsify. Every live base has the rail: rebase onto one \
             that does.",
            merge_base.get(..12).unwrap_or(merge_base)
        )));
    }
    install(rail_root, dir, &env)?;
    let base_listed = harness_of(dir, &env)?;
    let files = watched_files(&base_listed, &HARNESS);
    let mut diff = vec!["diff", "--quiet", merge_base, "HEAD", "--"];
    diff.extend(files.iter().map(String::as_str));
    let unchanged = Command::new("git")
        .args(&diff)
        .current_dir(&top)
        .env_clear()
        .envs(&env)
        .stdin(Stdio::null())
        .status()?;
    unless_stopped()?;
    match unchanged.code() {
        Some(0) => {
            tell("falsify: falsify, what it runs and how it is run are unchanged.");
            if let (Some(shard), Some(ledger_dir)) = (judging.shard, &ledger_dir) {
                let head = git(&["rev-parse", "HEAD"], &top, &env)?;
                let binary = base_binary(dir)?;
                let toolchain = ledger::toolchain_of(dir, &env)?;
                let ledger =
                    Ledger::unneeded(shard, (head.trim_end(), merge_base), &toolchain, &files);
                ledger::write(ledger_dir, &ledger, &binary)?;
            }
            return Ok(0);
        }
        Some(1) => {}
        _ => {
            return Err(Unjudged::Refused(format!(
                "falsify: git diff couldn't compare falsify's files with the base's: {unchanged}"
            )));
        }
    }
    tell("falsify: the branch changes falsify, so the base's falsify judges it too.");
    let mut args = vec![OsString::from("falsify"), "--base".into(), base.into()];
    if let Some(shard) = judging.shard {
        args.extend([
            "--shard".into(),
            format!("{}/{}", shard.index, shard.count).into(),
        ]);
    }
    if let Some(ledger_dir) = &ledger_dir {
        args.extend(["--ledger".into(), ledger_dir.into()]);
    }
    let judged = Command::new(dir.join("scripts/xtask.sh"))
        .args(&args)
        .current_dir(&top)
        .env_clear()
        .envs(&env)
        .stdin(Stdio::null())
        .status()?;
    unless_stopped()?;
    Ok(judged
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .unwrap_or(1))
}

/// The base's falsify, as its `--harness` built it in the worktree at `dir`, to copy beside a
/// ledger.
fn base_binary(dir: &Path) -> Result<Vec<u8>, Unjudged> {
    fs::read(dir.join(BASE_BINARY)).map_err(|e| {
        Unjudged::Refused(format!(
            "falsify: the base's falsify isn't at {BASE_BINARY} in its worktree, where its \
             --harness builds it, to leave beside the ledger: {e}"
        ))
    })
}

/// Installs the base's dependencies in its worktree, offline first, each try under capped, as the
/// Rust half installs its own worktree's.
fn install(rail_root: &Path, dir: &Path, env: &Env) -> Result<(), Unjudged> {
    let mut said = Vec::new();
    for mode in INSTALL_MODES {
        unless_stopped()?;
        let out = Command::new(rail_root.join("scripts/xtask.sh"))
            .args([
                "capped",
                "--memory",
                RUN_MEMORY,
                "--time",
                INSTALL_TIME,
                "--",
            ])
            .arg("pnpm")
            .args(INSTALL_ARGS)
            .arg(mode)
            .current_dir(dir)
            .env_clear()
            .envs(env)
            .stdin(Stdio::null())
            .output()?;
        if out.status.success() {
            return Ok(());
        }
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        said.push(format!(
            "`pnpm install {mode}` said:\n{}",
            indented_tail(&text)?
        ));
    }
    unless_stopped()?;
    Err(Unjudged::Refused(format!(
        "falsify: couldn't install the base's dependencies in its worktree.\n{}",
        said.join("\n")
    )))
}

/// What the base's falsify lists with `--harness`, run in its worktree; nothing when it fails, and
/// the branch's list stands alone.
fn harness_of(dir: &Path, env: &Env) -> Result<String, Unjudged> {
    let out = Command::new(dir.join("scripts/xtask.sh"))
        .args(["falsify", "--harness"])
        .current_dir(dir)
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()?;
    unless_stopped()?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    say(
        "falsify: the base's falsify --harness failed, so the branch's list of its files stands \
         alone.",
    );
    Ok(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watches_the_base_s_listed_files_the_branch_s_and_how_falsify_is_run_each_once() {
        let files = watched_files(
            "scripts/xtask.sh\nscripts/base-only.ts\n\n",
            &["scripts/head-only.ts", "Makefile"],
        );
        let mut expected: Vec<&str> = RUNNERS.to_vec();
        expected.extend(["scripts/base-only.ts", "scripts/head-only.ts"]);
        expected.sort_unstable();
        assert_eq!(files, expected);
    }

    /// The specifiers of `text`'s static and dynamic imports, and its re-exports, that start with
    /// `.`.
    fn relative_imports(text: &str) -> Vec<&str> {
        let mut found = Vec::new();
        for line in text.lines() {
            for opener in ["from \"", "import \"", "import(\""] {
                let Some((_, rest)) = line.split_once(opener) else {
                    continue;
                };
                if let Some((spec, _)) = rest.split_once('"')
                    && spec.starts_with('.')
                {
                    found.push(spec);
                }
            }
        }
        found
    }

    /// `spec` as a path from the repository's root, imported by the file at `from`.
    fn resolved(from: &str, spec: &str) -> String {
        let mut parts: Vec<&str> = from.split('/').collect();
        parts.pop();
        for part in spec.split('/') {
            match part {
                "." => {}
                ".." => {
                    parts.pop();
                }
                _ => parts.push(part),
            }
        }
        parts.join("/")
    }

    #[test]
    fn lists_every_file_the_scripts_it_lists_import() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let listed = |file: &str| HARNESS.iter().any(|h| file.starts_with(h));
        let mut seen = BTreeSet::new();
        let mut to_read: Vec<String> = HARNESS
            .iter()
            .filter(|h| Path::new(h).extension().is_some_and(|e| e == "ts"))
            .map(|h| (*h).to_owned())
            .collect();
        let mut unlisted = Vec::new();
        let mut followed = 0;
        while let Some(file) = to_read.pop() {
            if !seen.insert(file.clone()) {
                continue;
            }
            let text = std::fs::read_to_string(root.join(&file)).unwrap();
            for spec in relative_imports(&text) {
                let imported = resolved(&file, spec);
                followed += 1;
                if !listed(&imported) {
                    unlisted.push(format!("{file} imports {imported}"));
                }
                to_read.push(imported);
            }
        }
        assert_eq!(unlisted, Vec::<String>::new());
        // Or no import was followed, and the check above holds of nothing.
        assert_ne!(followed, 0, "{seen:?}");
    }
}
