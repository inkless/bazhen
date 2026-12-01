//! capped in a sandbox's PID namespace of its own, with no systemd scope: covered only below a
//! capped that proved it owns that namespace, and refused before its command starts otherwise.
//!
//! Each test makes a namespace of its own, a PID, mount and cgroup namespace with its own `/proc`
//! and `tini` as pid 1, as a container does, through the copy of `unshare` that
//! `BZ_CAPPED_TEST_UNSHARE` names. CI's Linux runner gives that copy the capability to make them,
//! so only `make test-capped-namespace` there runs these tests: nextest's `namespace` profile
//! selects them, and every other run leaves them out. The cgroup namespace hides the runner's
//! systemd scope, as a container's does, so capped sees none around it, and no session bus is
//! handed in, with a runtime directory of the test's own, so nothing in the namespace reaches the
//! user's systemd. A command proves it ran by the file it leaves. Nothing here is
//! signalled: each namespace ends when its `tini` does, once its command has.

#![cfg(target_os = "linux")]

use std::error::Error;
use std::path::PathBuf;
use std::process::{Command, Output};

use bazhen_capped::{CAPPED_ENV, OWNER_ENV, OWNS_ENV, RUN_ENV, TEST_HOST_MODE_ENV};

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

const UNSHARE_ENV: &str = "BZ_CAPPED_TEST_UNSHARE";
const CAPPED: &str = env!("CARGO_BIN_EXE_bazhen-capped");
const UNCOVERED: &str = "capped: a run in a sandbox needs a scope of its own or a capped that owns \
                         its PID namespace above it, and has neither: ";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("bz-namespace-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    /// The file a command that ran leaves.
    fn ran(&self) -> PathBuf {
        self.0.join("ran")
    }

    /// The namespace's runtime directory, which holds no session bus.
    fn runtime(&self) -> Result<PathBuf> {
        let dir = self.0.join("run");
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `pid_1` and its argv run as pid 1 of a namespace of their own, with no capped variable of the
/// test's own run around them, and no session bus.
fn in_namespace(scratch: &Scratch, pid_1: &[&str], owns: bool) -> Result<Output> {
    let unshare = std::env::var(UNSHARE_ENV)
        .map_err(|_| format!("{UNSHARE_ENV} names no unshare that can make PID namespaces"))?;
    let mut command = Command::new(unshare);
    command
        .args(["--pid", "--fork", "--mount-proc", "--cgroup"])
        .args(pid_1)
        .env_remove(CAPPED_ENV)
        .env_remove(RUN_ENV)
        .env_remove(TEST_HOST_MODE_ENV)
        .env_remove(OWNER_ENV)
        .env_remove(OWNS_ENV)
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env("XDG_RUNTIME_DIR", scratch.runtime()?);
    if owns {
        command.env(OWNS_ENV, "1");
    }
    Ok(command.output()?)
}

/// capped's argv for `command`, under a cap any runner has.
fn capped(command: &[&str]) -> Vec<String> {
    [CAPPED, "--memory", "1G", "--time", "2m", "--"]
        .iter()
        .chain(command)
        .map(|w| (*w).to_owned())
        .collect()
}

/// `argv` under `tini`, as a container's init.
fn under_tini(argv: &[String]) -> Vec<&str> {
    ["tini", "--"]
        .into_iter()
        .chain(argv.iter().map(String::as_str))
        .collect()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn refuses_a_run_with_no_scope_and_no_owner_before_its_command_starts() -> Result<()> {
    let scratch = Scratch::new("uncovered")?;
    let ran = scratch.ran();
    let argv = capped(&["touch", ran.to_str().ok_or("path")?]);
    let out = in_namespace(&scratch, &under_tini(&argv), false)?;
    let err = stderr(&out);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(
        err.contains(&format!("{UNCOVERED}systemd gave it no scope")),
        "{err}"
    );
    assert!(!ran.exists(), "{err}");
    Ok(())
}

#[test]
fn claims_its_namespace_and_covers_a_capped_below_it() -> Result<()> {
    let scratch = Scratch::new("owner")?;
    let ran = scratch.ran();
    let inner = capped(&["touch", ran.to_str().ok_or("path")?]);
    let inner: Vec<&str> = inner.iter().map(String::as_str).collect();
    let argv = capped(&inner);
    let out = in_namespace(&scratch, &under_tini(&argv), true)?;
    let err = stderr(&out);
    assert_eq!(out.status.code(), Some(0), "{err}");
    assert!(!err.contains(UNCOVERED), "{err}");
    assert!(ran.exists(), "{err}");
    Ok(())
}

#[test]
fn refuses_a_second_claim_while_a_capped_runs_in_the_namespace() -> Result<()> {
    let scratch = Scratch::new("two-owners")?;
    let ran = scratch.ran();
    let inner = capped(&["touch", ran.to_str().ok_or("path")?]);
    let claim = format!("{OWNS_ENV}=1");
    let mut again = vec!["env", "-u", OWNER_ENV, &claim];
    again.extend(inner.iter().map(String::as_str));
    let argv = capped(&again);
    let out = in_namespace(&scratch, &under_tini(&argv), true)?;
    let err = stderr(&out);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(
        err.contains(&format!(
            "{UNCOVERED}another capped runs in its PID namespace: pid 2"
        )),
        "{err}"
    );
    assert!(!ran.exists(), "{err}");
    Ok(())
}

#[test]
fn refuses_a_claim_where_pid_1_is_no_init_it_knows() -> Result<()> {
    let scratch = Scratch::new("no-init")?;
    let ran = scratch.ran();
    let argv = capped(&["touch", ran.to_str().ok_or("path")?]);
    // The shell stays pid 1 with capped its child: it has a command left after capped.
    let script = "\"$@\"; exit $?";
    let mut pid_1 = vec!["sh", "-c", script, "sh"];
    pid_1.extend(argv.iter().map(String::as_str));
    let out = in_namespace(&scratch, &pid_1, true)?;
    let err = stderr(&out);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(
        err.contains(&format!("{UNCOVERED}its pid 1 is sh")),
        "{err}"
    );
    assert!(!ran.exists(), "{err}");
    Ok(())
}

#[test]
fn refuses_an_owner_variable_that_names_no_capped_above() -> Result<()> {
    let scratch = Scratch::new("no-owner")?;
    let ran = scratch.ran();
    let owner = format!("{OWNER_ENV}=1:1:1:1");
    let mut named = vec!["env".to_owned(), owner];
    named.extend(capped(&["touch", ran.to_str().ok_or("path")?]));
    let out = in_namespace(&scratch, &under_tini(&named), false)?;
    let err = stderr(&out);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(
        err.contains(&format!(
            "{UNCOVERED}its {OWNER_ENV} names pid 1, which doesn't run above it"
        )),
        "{err}"
    );
    assert!(!ran.exists(), "{err}");
    Ok(())
}
