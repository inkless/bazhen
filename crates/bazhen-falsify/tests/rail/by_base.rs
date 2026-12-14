//! `scripts/xtask.sh falsify --by-base`, in a throwaway repository whose base's `scripts/xtask.sh`
//! is a stub falsify rail: with `falsify --harness` it leaves a stand-in for the falsify it would
//! have built and prints its tree's harness.txt; otherwise it logs where it ran from and exits
//! `STUB_EXIT`. A stub `pnpm` stands in for the install.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use bazhen_falsify::ledger::{self, Half};

use crate::fixture::{RAIL, Result};

const STUB_RAIL: &str = r#"#!/bin/sh
if [ "$2" = --harness ]; then
  [ "${STUB_BASE_HARNESS_FAILS:-}" = 1 ] && exit 1
  mkdir -p "$(dirname "$0")/../target/xtask/debug"
  echo "the base's falsify" > "$(dirname "$0")/../target/xtask/debug/bazhen-falsify"
  cat "$(dirname "$0")/../harness.txt"
  exit 0
fi
echo "RAIL $0 IN $(pwd) $*" >> "$STUB_LOG"
exit "${STUB_EXIT:-0}"
"#;

const STUB_PNPM: &str = r#"#!/bin/sh
echo "PNPM: $*" >> "$STUB_LOG"
[ "${STUB_INSTALL_FAIL:-}" = 1 ] && exit 1
exit 0
"#;

/// A base with a rail, whose falsify lists itself and `scripts/base-only.ts`, and a branch.
struct BaseFx {
    root: PathBuf,
    repo: PathBuf,
    tmp: PathBuf,
    log: PathBuf,
}

impl Drop for BaseFx {
    fn drop(&mut self) {
        // What a case leaves, the next run's fixture is fresh of.
        let _ = fs::remove_dir_all(&self.root);
    }
}

static FIXTURES: AtomicUsize = AtomicUsize::new(0);

impl BaseFx {
    fn new(rail: bool) -> Result<Self> {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "falsify-by-base-{}-{}",
            std::process::id(),
            FIXTURES.fetch_add(1, Ordering::SeqCst)
        ));
        if root.exists() {
            fs::remove_dir_all(&root)?;
        }
        let bin = root.join("bin");
        for dir in [root.join("repo"), root.join("tmp"), bin.clone()] {
            fs::create_dir_all(dir)?;
        }
        let root = root.canonicalize()?;
        fs::write(bin.join("pnpm"), STUB_PNPM)?;
        fs::set_permissions(bin.join("pnpm"), fs::Permissions::from_mode(0o755))?;
        let fx = Self {
            repo: root.join("repo"),
            tmp: root.join("tmp"),
            log: root.join("stub.log"),
            root,
        };
        fs::write(&fx.log, "")?;
        fx.git(&["init", "--quiet", "--initial-branch=main"])?;
        fx.git(&["config", "user.name", "Falsify Test"])?;
        fx.git(&["config", "user.email", "falsify@example.com"])?;
        let mut base = vec![
            ("scripts/xtask.sh", STUB_RAIL),
            ("scripts/base-only.ts", "export {};\n"),
            ("scripts/test-calls.ts", "export {};\n"),
            ("harness.txt", "scripts/xtask.sh\nscripts/base-only.ts\n"),
            ("package.json", "{}\n"),
            ("notes.txt", "one\n"),
            ("crates/bazhen-falsify/src/lib.rs", "\n"),
        ];
        if rail {
            base.push(("crates/bazhen-falsify/Cargo.toml", ""));
        }
        fx.commit(&base, "base")?;
        fs::set_permissions(
            fx.repo.join("scripts/xtask.sh"),
            fs::Permissions::from_mode(0o755),
        )?;
        fx.git(&["commit", "--quiet", "-am", "make the rail runnable"])?;
        fx.git(&["checkout", "--quiet", "-b", "work"])?;
        Ok(fx)
    }

    fn env(&self) -> Vec<(String, String)> {
        let path = format!(
            "{}:{}",
            self.root.join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        vec![
            ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ("PATH".into(), path),
            ("TMPDIR".into(), self.tmp.display().to_string()),
            ("STUB_LOG".into(), self.log.display().to_string()),
        ]
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        let out = Command::new("git")
            .args(args)
            .current_dir(&self.repo)
            .env_clear()
            .envs(std::env::vars().filter(|(name, _)| !name.starts_with("GIT_")))
            .envs(self.env())
            .stdin(Stdio::null())
            .output()?;
        if !out.status.success() {
            return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr)).into());
        }
        Ok(String::from_utf8(out.stdout)?)
    }

    fn commit(&self, files: &[(&str, &str)], message: &str) -> Result<()> {
        for (file, text) in files {
            let path = self.repo.join(file);
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::write(path, text)?;
        }
        let mut add = vec!["add"];
        add.extend(files.iter().map(|(file, _)| *file));
        self.git(&add)?;
        self.git(&["commit", "--quiet", "-m", message])?;
        Ok(())
    }

    /// `scripts/xtask.sh falsify --by-base --base main` in the branch, with `extra` set.
    fn by_base(&self, extra: &[(&str, &str)]) -> Result<ByBase> {
        self.by_base_with(&[], extra)
    }

    /// `scripts/xtask.sh falsify --by-base --base main`, then `args`, in the branch, with `extra`
    /// set.
    fn by_base_with(&self, args: &[&str], extra: &[(&str, &str)]) -> Result<ByBase> {
        let out = Command::new(RAIL)
            .args(["falsify", "--by-base", "--base", "main"])
            .args(args)
            .current_dir(&self.repo)
            .env_clear()
            .envs(std::env::vars().filter(|(name, _)| !name.starts_with("GIT_")))
            .envs(self.env())
            .envs(extra.iter().copied())
            .stdin(Stdio::null())
            .output()?;
        let log = fs::read_to_string(&self.log)?;
        let lines = |prefix: &str| -> Vec<String> {
            log.lines()
                .filter(|l| l.starts_with(prefix))
                .map(str::to_owned)
                .collect()
        };
        Ok(ByBase {
            status: out.status.code(),
            ran: lines("RAIL "),
            installs: lines("PNPM: install "),
            left: fs::read_dir(&self.tmp)?
                .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
                .collect::<Result<_, _>>()?,
            said: format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
        })
    }
}

/// How a `--by-base` run ended: its exit, each run of the base's falsify, each install it tried,
/// what it left under TMPDIR, and what it said.
#[derive(Debug)]
struct ByBase {
    status: Option<i32>,
    ran: Vec<String>,
    installs: Vec<String>,
    left: Vec<String>,
    said: String,
}

/// Whether `line` is the base's stub rail, run from a falsify worktree, judging the checkout at
/// `repo` against main.
fn from_the_base_s_worktree(line: &str, repo: &Path) -> bool {
    line.starts_with("RAIL /")
        && line.contains("/bz-falsify-")
        && line.ends_with(&format!(
            "/scripts/xtask.sh IN {} falsify --base main",
            repo.display()
        ))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_a_branch_that_changes_falsify_with_the_base_s_falsify_on_its_exit_code() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fx = BaseFx::new(true)?;
    fx.commit(
        &[("crates/bazhen-falsify/src/lib.rs", "// weakened\n")],
        "change falsify",
    )?;
    let run = fx.by_base(&[("STUB_EXIT", "3")])?;
    assert_eq!(
        (run.status, run.ran.len(), run.left.len()),
        (Some(3), 1, 0),
        "{run:?}"
    );
    assert!(from_the_base_s_worktree(&run.ran[0], &fx.repo), "{run:?}");
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn hands_its_shard_and_ledger_to_the_base_s_falsify() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fx = BaseFx::new(true)?;
    fx.commit(
        &[("crates/bazhen-falsify/src/lib.rs", "// weakened\n")],
        "change falsify",
    )?;
    let run = fx.by_base_with(&["--shard", "2/3", "--ledger", "ledgers/two"], &[])?;
    assert_eq!((run.status, run.ran.len()), (Some(0), 1), "{run:?}");
    let ledger = fx.repo.join("ledgers/two");
    assert!(
        run.ran[0].ends_with(&format!(
            "/scripts/xtask.sh IN {} falsify --base main --shard 2/3 --ledger {}",
            fx.repo.display(),
            ledger.display()
        )),
        "{run:?}"
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_ledger_the_base_s_falsify_gathers_when_it_had_nothing_to_judge() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fx = BaseFx::new(true)?;
    fx.commit(&[("notes.txt", "two\n")], "change notes")?;
    let main = fx.git(&["rev-parse", "main"])?;
    let head = fx.git(&["rev-parse", "HEAD"])?;
    for k in 1..=3 {
        let shard = format!("{k}/3");
        let dir = format!("ledgers/base-{k}");
        let run = fx.by_base_with(&["--shard", &shard, "--ledger", &dir], &[])?;
        assert_eq!((run.status, run.ran.len()), (Some(0), 0), "{run:?}");
    }
    let ledgers = ledger::read_all(&fx.repo.join("ledgers"))?;
    let first = &ledgers["base-1"];
    assert_eq!(
        (
            first.half,
            first.judged.as_str(),
            first.falsify.as_str(),
            first.code
        ),
        (Half::Base, head.trim_end(), main.trim_end(), 0),
        "{first:?}"
    );
    assert!(
        first.assignment.contains("unchanged scripts/xtask.sh\n"),
        "{first:?}"
    );
    let gathered = ledger::gather(Half::Base, &ledgers);
    assert_eq!(gathered.code, 0, "{:?}", gathered.said);
    assert_eq!(
        fs::read_to_string(fx.repo.join("ledgers/base-1").join(ledger::BINARY_FILE))?,
        "the base's falsify\n"
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_a_change_to_a_file_only_the_base_s_falsify_lists() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fx = BaseFx::new(true)?;
    fx.commit(
        &[("scripts/base-only.ts", "export const weaker = true;\n")],
        "change base-only",
    )?;
    let run = fx.by_base(&[])?;
    assert_eq!((run.status, run.ran.len()), (Some(0), 1), "{run:?}");
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_a_change_to_a_file_only_the_branch_s_falsify_lists() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fx = BaseFx::new(true)?;
    fx.commit(
        &[("scripts/test-calls.ts", "export const weaker = true;\n")],
        "change test-calls",
    )?;
    let run = fx.by_base(&[])?;
    assert_eq!((run.status, run.ran.len()), (Some(0), 1), "{run:?}");
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn judges_a_change_to_how_falsify_is_run() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fx = BaseFx::new(true)?;
    fx.commit(
        &[("package.json", "{ \"scripts\": {} }\n")],
        "change package.json",
    )?;
    let run = fx.by_base(&[])?;
    assert_eq!((run.status, run.ran.len()), (Some(0), 1), "{run:?}");
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_branch_that_changes_none_of_falsify_s_files_to_falsify_alone() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fx = BaseFx::new(true)?;
    fx.commit(&[("notes.txt", "two\n")], "change notes")?;
    let run = fx.by_base(&[("STUB_EXIT", "3")])?;
    assert_eq!(
        (run.status, run.ran.len(), run.left.len()),
        (Some(0), 0, 0),
        "{run:?}"
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_without_judging_when_the_base_s_dependencies_don_t_install() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fx = BaseFx::new(true)?;
    fx.commit(
        &[("crates/bazhen-falsify/src/lib.rs", "// weakened\n")],
        "change falsify",
    )?;
    let run = fx.by_base(&[("STUB_INSTALL_FAIL", "1")])?;
    assert_eq!(
        (
            run.status,
            run.ran.len(),
            run.left.len(),
            run.installs.clone(),
            run.said
                .contains("couldn't install the base's dependencies in its worktree")
        ),
        (
            Some(1),
            0,
            0,
            vec![
                "PNPM: install --frozen-lockfile --ignore-scripts --offline".to_owned(),
                "PNPM: install --frozen-lockfile --ignore-scripts --prefer-offline".to_owned(),
            ],
            true
        ),
        "{run:?}"
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn goes_on_with_the_branch_s_list_when_the_base_s_harness_fails() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fx = BaseFx::new(true)?;
    fx.commit(
        &[("crates/bazhen-falsify/src/lib.rs", "// weakened\n")],
        "change falsify",
    )?;
    let run = fx.by_base(&[("STUB_BASE_HARNESS_FAILS", "1"), ("STUB_EXIT", "3")])?;
    assert_eq!((run.status, run.ran.len()), (Some(3), 1), "{run:?}");
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_base_whose_falsify_has_no_rail_before_it_installs_or_runs_anything() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let fx = BaseFx::new(false)?;
    fx.commit(
        &[("crates/bazhen-falsify/src/lib.rs", "// weakened\n")],
        "change falsify",
    )?;
    let run = fx.by_base(&[("STUB_EXIT", "3")])?;
    assert_eq!(
        (
            run.status,
            run.ran.len(),
            run.installs.len(),
            run.left.len(),
            run.said.contains(
                "has no falsify rail (crates/bazhen-falsify/Cargo.toml), so its falsify can't \
                 judge a branch that changes falsify. Every live base has the rail: rebase onto \
                 one that does."
            )
        ),
        (Some(1), 0, 0, 0, true),
        "{run:?}"
    );
    Ok(())
}
