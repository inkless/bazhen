//! `scripts/capped-runner.sh`, the target runner: it runs a test binary under the run that encloses
//! it only when the mark names an ancestor, started when the mark says, running the binary the mark
//! names, and refuses every other mark. The refusals run nothing, so they run anywhere; the one
//! that runs capped signals what it starts, so it runs in a sandbox alone.

use std::error::Error;
use std::ffi::OsString;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use bazhen_capped::{EXE_ENV, RUN_ENV, output, start_token};

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The runner, started by this process, so this process is its parent.
fn runner(vars: &[(&str, OsString)], args: &[&str]) -> Result<Output> {
    let mut command = Command::new("/bin/sh");
    command
        .arg(root().join("scripts").join("capped-runner.sh"))
        .args(args)
        .env_remove(RUN_ENV)
        .env_remove(EXE_ENV)
        .env_remove("INSIDE_MUTANTS");
    for (name, value) in vars {
        command.env(name, value);
    }
    Ok(command.output()?)
}

/// This process's start, as the runner reads it.
fn own_start() -> Result<String> {
    let pid = std::process::id().to_string();
    if cfg!(target_os = "macos") {
        let args = ["LC_ALL=C", "ps", "-o", "lstart=", "-p", &pid].map(str::to_owned);
        let lstart = output("env", &args, Duration::from_secs(10))?.ok_or("ps gave no start")?;
        Ok(start_token(&lstart))
    } else {
        let line = std::fs::read("/proc/self/stat")?;
        let ticks = bazhen_pid::stat::start_ticks(&line).ok_or("no start in /proc/self/stat")?;
        Ok(ticks.to_string())
    }
}

fn identity(path: &Path) -> Result<String> {
    let file = std::fs::metadata(path)?;
    Ok(format!("{}:{}", file.dev(), file.ino()))
}

/// A mark that names this process, from `start`, running the binary `exe` is.
fn mark(start: &str, exe: &Path) -> Result<Vec<(&'static str, OsString)>> {
    marked(start, exe, exe)
}

/// A mark that names this process, from `start`, running the binary `exe` is, and the path to
/// that binary as `path`.
fn marked(start: &str, exe: &Path, path: &Path) -> Result<Vec<(&'static str, OsString)>> {
    let pid = std::process::id();
    Ok(vec![
        (RUN_ENV, format!("{pid}:{start}:{}", identity(exe)?).into()),
        (EXE_ENV, path.as_os_str().to_owned()),
    ])
}

fn refusal(output: &Output) -> (Option<i32>, String, bool) {
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.code(), stderr, output.stdout.is_empty())
}

#[track_caller]
fn assert_refuses(vars: &[(&str, OsString)], why: &str) -> Result<()> {
    let ran = runner(vars, &["--test-binary", "--", "echo", "ran"])?;
    let (code, stderr, quiet) = refusal(&ran);
    assert!(
        code == Some(1) && quiet && stderr.contains(why),
        "{code:?} {quiet} {stderr}"
    );
    Ok(())
}

#[test]
fn refuses_a_mark_of_another_shape() {
    for bad in [
        "",
        "x",
        "12:34:56",
        "2:3:4:5:6",
        "1:5:6:7",
        "-3:4:5:6",
        "3:4:5:6x",
    ] {
        assert_refuses(&[(RUN_ENV, bad.into())], "is no mark of a run").unwrap();
    }
}

#[test]
fn refuses_a_mark_of_no_ancestor() {
    // Its own pid as a shell's child: a pid that is no ancestor of the runner's.
    let exe = std::env::current_exe().unwrap();
    let child = Command::new("/bin/sh")
        .args(["-c", "echo $$"])
        .output()
        .unwrap();
    let pid = String::from_utf8(child.stdout).unwrap();
    let forged = format!("{}:1:{}", pid.trim(), identity(&exe).unwrap());
    assert_refuses(&[(RUN_ENV, forged.into())], "no ancestor is the run").unwrap();
}

#[test]
fn refuses_an_ancestor_that_started_at_another_time() {
    let exe = std::env::current_exe().unwrap();
    assert_refuses(&mark("1", &exe).unwrap(), "it started at another time").unwrap();
}

#[test]
fn refuses_an_ancestor_that_runs_another_binary() {
    let start = own_start().unwrap();
    let (own, other) = (std::env::current_exe().unwrap(), PathBuf::from("/bin/sh"));
    if cfg!(target_os = "macos") {
        // macOS has no /proc/<pid>/exe, so the runner can't ask what the ancestor runs: it holds
        // the path the run named to the binary its mark names.
        let mark = marked(&start, &own, &other).unwrap();
        assert_refuses(&mark, "isn't the binary").unwrap();
    } else {
        let mark = mark(&start, &other).unwrap();
        assert_refuses(&mark, "doesn't run the binary").unwrap();
    }
}

#[test]
fn refuses_to_build_in_a_cargo_mutants_copy() {
    assert_refuses(
        &[("INSIDE_MUTANTS", "true".into())],
        "a cargo-mutants copy never builds its own cap",
    )
    .unwrap();
}

/// `probe`'s output under a capped run, through the runner or not.
fn under_capped(through_runner: bool, probe: &str) -> Result<(Option<i32>, Vec<String>)> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_bazhen-capped"));
    command.args(["--memory", "1G", "--time", "1m", "--"]);
    if through_runner {
        command
            .arg("/bin/sh")
            .arg(root().join("scripts").join("capped-runner.sh"))
            .args(["--test-binary", "--"]);
    }
    let ran = command
        .args(["/bin/sh", "-c", probe])
        .env_remove(RUN_ENV)
        .output()?;
    let stdout = String::from_utf8_lossy(&ran.stdout);
    let lines = stdout.lines().map(str::to_owned).collect();
    Ok((ran.status.code(), lines))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_a_test_binary_under_the_capped_the_mark_names_by_its_name_with_no_descriptor_left() {
    bazhen_test_signal::require_sandbox().unwrap();
    // What the test binary sees: its parent's name, and the descriptors it holds. macOS has no
    // /proc: ps names the parent by the path it was started as.
    let probe = if cfg!(target_os = "macos") {
        "basename \"$(ps -o comm= -p $PPID)\"; ls /dev/fd | sort -n | tr '\\n' ' '"
    } else {
        "cat /proc/$PPID/comm; ls /proc/self/fd | sort -n | tr '\\n' ' '"
    };
    let (code, seen) = under_capped(true, probe).unwrap();
    let (_, direct) = under_capped(false, probe).unwrap();
    assert_eq!(
        (code, seen.first().map(String::as_str), seen.get(1)),
        (Some(0), Some("bazhen-capped"), direct.get(1)),
        "through the runner {seen:?}, under capped alone {direct:?}"
    );
}
