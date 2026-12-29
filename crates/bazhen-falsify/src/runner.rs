//! What runs tests and mutants for falsify's Rust half and for the holder's mutant sweep: each
//! command under `scripts/xtask.sh capped`, whose caps are the run's limits, each mutant applied
//! only for the body it is given and undone however that body ends.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_rails::{CAPPED_KILLS_ENV as KILLS_ENV, Env};
use serde_json::{Value, json};

use crate::binaries::{SHADOW, SHADOW_STEP};
use crate::build_scope::{Scope, scope_of};
use crate::mutants::{Mutant, in_turn_by_file, mutant_listing, parse_mutants};
use crate::nextest::rust_test_ids;
use crate::rust_half::{
    INSTALL_ARGS, INSTALL_MODES, INSTALL_TIME, LIBTEST_JSON_VERSION, LIST_TIME, Limits, RUN_MEMORY,
    SHADOW_TIME, TEST_BUILD, Unjudged, built_in, git, indented_tail, isolated, left_running, say,
    unless_stopped, without_capped_report,
};
use crate::text::printable;

/// A run's output and what capped said of it.
#[derive(Debug, Default)]
pub(crate) struct Ran {
    pub(crate) out: String,
    /// How long cargo said the build took, as it says it: `5.41s`, `1m 05s`.
    pub(crate) built_in: Option<String>,
    pub(crate) timed_out: bool,
    pub(crate) memory_killed: bool,
    pub(crate) left: Option<String>,
    /// The code nextest itself exited with: capped's own when it passed nextest's on, and 0 when
    /// capped failed a run nextest passed. `None` when a signal ended it.
    pub(crate) exit: Option<i32>,
    /// What the run said on stderr: nextest's, capped's, and the rail's that starts capped.
    pub(crate) err: String,
}

/// What capped said its command exited with, from capped's `status` and what it printed in
/// `err`: capped fails a run its command passed only with a line that says so.
fn command_exit(status: ExitStatus, err: &str) -> Option<i32> {
    if err
        .lines()
        .any(|l| l.starts_with("capped: the run fails, though its command passed: "))
    {
        Some(0)
    } else {
        status.code()
    }
}

/// Runs tests and mutants in a tree, every command under capped.
pub(crate) struct Runner {
    /// The tree its commands run in, and its mutants are applied to.
    pub(crate) dir: PathBuf,
    /// Where it writes what its commands say, its patch and its nextest profile.
    pub(crate) scratch: PathBuf,
    /// The tree whose `scripts/xtask.sh` runs capped.
    pub(crate) rail_root: PathBuf,
    /// The caller's environment.
    pub(crate) env: Env,
    /// cargo's: the gates', building into a target folder of the runner's own.
    pub(crate) cargo_env: Env,
    pub(crate) timeout_ms: u64,
    /// Whether `FALSIFY_RUST_TIMEOUT_MS` set [`Runner::timeout_ms`], which then is each mutant's
    /// run's limit exactly.
    pub(crate) timeout_set: bool,
}

impl Runner {
    pub(crate) fn rust_env(&self) -> Env {
        self.cargo_env.clone()
    }

    /// The capped built from the tree the runner was built from, as [`crate::pinned::capped`].
    pub(crate) fn capped(&self) -> Result<Command, Unjudged> {
        crate::pinned::capped(&self.rail_root, &self.cargo_env)
    }

    /// Runs `command` in the worktree, its output to `file`, its stderr to `err_file` if given.
    pub(crate) fn capture(
        &self,
        command: Command,
        env: Env,
        file: &str,
        err_file: Option<&str>,
    ) -> Result<(bool, String, String), Unjudged> {
        let (status, out, err) = self.capture_status(command, env, file, err_file)?;
        Ok((status.success(), out, err))
    }

    /// As [`Runner::capture`], with how the command exited rather than only whether it succeeded.
    fn capture_status(
        &self,
        mut command: Command,
        env: Env,
        file: &str,
        err_file: Option<&str>,
    ) -> Result<(ExitStatus, String, String), Unjudged> {
        let out_path = self.scratch.join(file);
        command
            .current_dir(&self.dir)
            .env_clear()
            .envs(env)
            .stdin(Stdio::null())
            .stdout(fs::File::create(&out_path)?);
        if let Some(err) = err_file {
            command.stderr(fs::File::create(self.scratch.join(err))?);
        }
        unless_stopped()?;
        let status = command.status()?;
        unless_stopped()?;
        // Read lossily: a tool's stderr need not be UTF-8, and is only ever told on.
        let err = match err_file {
            Some(e) => String::from_utf8_lossy(&fs::read(self.scratch.join(e))?).into_owned(),
            None => String::new(),
        };
        Ok((status, fs::read_to_string(out_path)?, err))
    }

    /// As [`Runner::capture`], with the Rust half's environment, saying what `command` says on
    /// stderr, kept in `err_file`, on falsify's too as it is written.
    pub(crate) fn capture_telling(
        &self,
        command: Command,
        file: &str,
        err_file: &str,
    ) -> Result<(bool, String, String), Unjudged> {
        let err_path = self.scratch.join(err_file);
        // What an earlier run of it said would be told again.
        match fs::remove_file(&err_path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        let done = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| tell_as_written(&err_path, &done));
            let captured = self.capture(command, self.rust_env(), file, Some(err_file));
            done.store(true, Ordering::SeqCst);
            captured
        })
    }

    /// Runs `command` in the worktree with `env`, its stdout and stderr both to `log`: whether it
    /// succeeded, and what it said.
    fn logged(
        &self,
        mut command: Command,
        env: Env,
        log: &str,
    ) -> Result<(bool, String), Unjudged> {
        let path = self.scratch.join(log);
        let out = fs::File::create(&path)?;
        command
            .current_dir(&self.dir)
            .env_clear()
            .envs(env)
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
        let mut command = self.capped()?;
        command.args(["--memory", RUN_MEMORY, "--time", INSTALL_TIME, "--", "pnpm"]);
        command.args(args);
        let (ok, said) = self.logged(command, isolated(&self.env), log)?;
        Ok((!ok).then(|| indented_tail(&without_capped_report(&said))))
    }

    /// Writes HEAD's protocol shadow in the tree by [`SHADOW_STEP`], as the vitest half writes its
    /// worktree's. The step builds xtask through the tree's own `scripts/xtask.sh`, into the
    /// tree's `target/xtask`, so each tree pays a whole build of it.
    ///
    /// # Errors
    ///
    /// Why no new Rust test that reads the shadow can be judged: the step failed, with the end of
    /// what it said.
    pub(crate) fn write_shadow(&self) -> Result<(), Unjudged> {
        let start = Instant::now();
        let mut command = self.capped()?;
        command.args(["--memory", RUN_MEMORY, "--time", SHADOW_TIME, "--"]);
        command.args(SHADOW_STEP);
        let (ok, said) = self.logged(command, self.rust_env(), "falsify-shadow.log")?;
        if !ok {
            return Err(Unjudged::Refused(format!(
                "falsify: `{}` failed where the Rust tests run, so it couldn't write HEAD's \
                 protocol shadow, and no new Rust test that reads {SHADOW} can be judged.\nThe \
                 end of what it said:\n{}",
                SHADOW_STEP.join(" "),
                indented_tail(&without_capped_report(&said))
            )));
        }
        say(&format!(
            "falsify: wrote HEAD's protocol shadow where the Rust tests run in {} s",
            start.elapsed().as_secs_f64().round()
        ));
        Ok(())
    }

    /// Installs and builds the worktree's Node dependencies, as the vitest half does its own
    /// worktree's, when the tree has a pnpm lockfile.
    pub(crate) fn install_node(&self) -> Result<(), Unjudged> {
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

    /// The nextest list report of `scope` in the tree as it stands, or `None` when it couldn't
    /// list the tests. A tree with no Cargo workspace has none.
    pub(crate) fn list_tests(&self, scope: &Scope) -> Result<Option<Value>, Unjudged> {
        Ok(self.list_said(&scope.args())?.0)
    }

    /// As [`Runner::list_tests`], of the tests cargo's arguments `selection` select, with what the
    /// listing said on stderr, which it says on falsify's too.
    pub(crate) fn list_said(
        &self,
        selection: &[&str],
    ) -> Result<(Option<Value>, String), Unjudged> {
        if !self.dir.join("Cargo.toml").exists() {
            return Ok((Some(json!({ "rust-suites": {} })), String::new()));
        }
        let mut command = self.capped()?;
        command.args(["--memory", RUN_MEMORY, "--time", LIST_TIME, "--"]);
        command.args(["cargo-nextest", "nextest", "list"]);
        command.args(selection);
        command.args(TEST_BUILD);
        command.args(["--message-format", "json"]);
        // As the runs have it, so a test's filter-match says whether they run it.
        command.args(["--run-ignored", "all"]);
        let (ok, out, said) = self.capture_telling(command, "falsify-nextest.json", LIST_ERR)?;
        let report = serde_json::from_str::<Value>(&out).ok();
        Ok((report.filter(|r| ok && rust_test_ids(r).is_ok()), said))
    }

    /// The mutants cargo-mutants lists with `selection`, each file's in turn.
    pub(crate) fn list_mutants(&self, selection: &[&OsStr]) -> Result<Vec<Mutant>, String> {
        let mut command = self.capped().map_err(|e| e.to_string())?;
        command.args(["--memory", RUN_MEMORY, "--time", LIST_TIME, "--"]);
        command.args([
            "cargo-mutants",
            "mutants",
            "--list",
            "--json",
            "--no-config",
        ]);
        command.args(selection);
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

    /// The crates a run of the tests of `owners` builds, from cargo's metadata; or why it is the
    /// workspace.
    ///
    /// # Errors
    ///
    /// A stop that came while `cargo metadata` ran.
    pub(crate) fn scope(
        &self,
        owners: &BTreeSet<String>,
    ) -> Result<Result<Scope, String>, Unjudged> {
        Ok(self
            .metadata()?
            .and_then(|metadata| scope_of(&metadata, owners).map_err(|e| e.to_string())))
    }

    /// `cargo metadata` of the tree, with the test build's options, or why it can't be had.
    pub(crate) fn metadata(&self) -> Result<Result<Value, String>, Unjudged> {
        let mut command = self.capped()?;
        command.args(["--memory", RUN_MEMORY, "--time", LIST_TIME, "--"]);
        command.args(["cargo", "metadata", "--format-version", "1"]);
        command.args(TEST_BUILD);
        let (ok, out, _) =
            match self.capture(command, self.rust_env(), "falsify-metadata.json", None) {
                Ok(captured) => captured,
                Err(stop @ Unjudged::Stopped(_)) => return Err(stop),
                Err(e) => return Ok(Err(e.to_string())),
            };
        if !ok {
            return Ok(Err("`cargo metadata` failed".to_owned()));
        }
        Ok(serde_json::from_str(&out).map_err(|e| format!("`cargo metadata` printed {e}")))
    }

    /// Runs the tests `filter` selects once, within `limits`, in a capped scope of their own, and
    /// returns nextest's libtest-json-plus output, however it exited, and what capped said of it.
    pub(crate) fn run_tests(
        &self,
        scope: &Scope,
        filter: &str,
        limits: &Limits,
    ) -> Result<Ran, Unjudged> {
        let profile_file = self.scratch.join("falsify-nextest.toml");
        fs::write(&profile_file, &limits.profile)?;
        let kills = self.scratch.join("falsify-memory-kills");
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
        let mut command = self.capped()?;
        command.args([
            bazhen_rails::OWN_SCOPE_FLAG,
            "--memory",
            RUN_MEMORY,
            "--time",
            &time,
            "--",
        ]);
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
        command.args(["--run-ignored", "all", "-E", filter]);
        let (status, out, err) = self.capture_status(
            command,
            env,
            "falsify-results.json",
            Some("falsify-capped.log"),
        )?;
        Ok(Ran {
            exit: command_exit(status, &err),
            out,
            built_in: built_in(&err),
            timed_out: err
                .lines()
                .any(|l| l.starts_with("capped: stopped at the ") && l.ends_with(" time cap")),
            memory_killed: kills.exists(),
            left: left_running(&err),
            err,
        })
    }

    /// Applies `mutant` and, only if its file really changed, runs `body`; then undoes it,
    /// whatever happened. False when the patch left the file as it was, so nothing ran.
    pub(crate) fn with_mutant(
        &self,
        mutant: &Mutant,
        body: impl FnOnce() -> Result<(), Unjudged>,
    ) -> Result<bool, Unjudged> {
        let path = self.dir.join(&mutant.file);
        if !path.exists() {
            return Ok(false);
        }
        let original = fs::read(&path)?;
        let patch_file = self.scratch.join("falsify-mutant.patch");
        fs::write(&patch_file, &mutant.patch)?;
        // Not applied, the file is unchanged, which is what decides.
        let _ = git(
            &["apply", &patch_file.to_string_lossy()],
            &self.dir,
            &self.env,
        );
        let applied = fs::read(&path)? != original;
        let ran = if applied { body() } else { Ok(()) };
        // The bytes it had, not the index's: a tree may hold edits not yet committed.
        let undone = fs::write(&path, &original);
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

    /// Whether `mutant` applies, as [`Runner::with_mutant`] finds it, with nothing run under it.
    /// The file keeps its bytes and its modified time: nothing is built while it is checked, so a
    /// build after it has nothing to rebuild for it.
    pub(crate) fn applies(&self, mutant: &Mutant) -> Result<bool, Unjudged> {
        let path = self.dir.join(&mutant.file);
        let modified = fs::metadata(&path).and_then(|m| m.modified()).ok();
        let applied = self.with_mutant(mutant, || Ok(()))?;
        if let Some(modified) = modified {
            fs::File::options()
                .write(true)
                .open(&path)?
                .set_modified(modified)?;
        }
        Ok(applied)
    }
}

/// Where a listing's stderr is kept, as it is told on.
const LIST_ERR: &str = "falsify-nextest.err";

/// Says each line written to `path`, the stderr of a command running, as it is written, until
/// `done`, then what is left: a listing that builds for minutes says what it is building.
fn tell_as_written(path: &Path, done: &AtomicBool) {
    let mut file = None;
    let mut written = Vec::new();
    let mut told = 0;
    loop {
        let finished = done.load(Ordering::SeqCst);
        if file.is_none() {
            file = fs::File::open(path).ok();
        }
        if let Some(file) = file.as_mut() {
            // A read that fails is tried again; the command's stderr is still read whole after.
            let _ = file.read_to_end(&mut written);
        }
        let unsaid = written.get(told..).unwrap_or_default();
        let lines = if finished {
            unsaid.len()
        } else {
            unsaid
                .iter()
                .rposition(|b| *b == b'\n')
                .map_or(0, |end| end + 1)
        };
        if let Some(lines) = unsaid.get(..lines).filter(|l| !l.is_empty()) {
            say(&printable(String::from_utf8_lossy(lines).trim_end()));
            told += lines.len();
        }
        if finished {
            return;
        }
        thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    const LIB: &str = "fn a() -> u8 {\n    1\n}\n";

    fn mutant(file: &str, to: &str) -> Mutant {
        Mutant {
            name: format!("{file}: 1 -> {to}"),
            file: file.to_owned(),
            patch: format!(
                "--- a/{file}\n+++ b/{file}\n@@ -1,3 +1,3 @@\n fn a() -> u8 {{\n-    1\n+    {to}\n }}\n"
            ),
        }
    }

    #[test]
    fn finds_a_mutant_applies_exactly_when_the_serial_run_would_run_under_it()
    -> Result<(), Unjudged> {
        let dir = std::env::temp_dir().join(format!("falsify-applies-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let env: Env = ["PATH", "HOME"]
            .iter()
            .filter_map(|k| Some((OsString::from(k), std::env::var_os(k)?)))
            .collect();
        let runner = Runner {
            dir: dir.clone(),
            scratch: dir.clone(),
            rail_root: dir.clone(),
            env,
            cargo_env: Env::new(),
            timeout_ms: 0,
            timeout_set: false,
        };
        let then = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut seen = Vec::new();
        // One that applies, one over the same span, one whose source moved, one whose file is gone.
        for (source, m) in [
            (LIB, mutant("lib.rs", "2")),
            (LIB, mutant("lib.rs", "0")),
            (
                "// moved\nfn a() -> u8 {\n    7\n}\n",
                mutant("lib.rs", "2"),
            ),
            (LIB, mutant("gone.rs", "2")),
        ] {
            let path = dir.join("lib.rs");
            fs::write(&path, source)?;
            fs::File::options()
                .write(true)
                .open(&path)?
                .set_modified(then)?;
            let checked = runner.applies(&m)?;
            let left = (fs::read_to_string(&path)?, fs::metadata(&path)?.modified()?);
            let mut ran = false;
            let applied = runner.with_mutant(&m, || {
                ran = true;
                Ok(())
            })?;
            assert_eq!((checked, ran), (applied, applied), "{}", m.name);
            assert_eq!(left, (source.to_owned(), then), "{}", m.name);
            seen.push(checked);
        }
        fs::remove_dir_all(&dir)?;
        assert_eq!(seen, [true, true, false, false]);
        Ok(())
    }
}
