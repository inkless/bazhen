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
//! user's systemd. A command proves it ran by the file it leaves. The test signals nothing: what
//! escapes a run is killed by the capped that owns the namespace, through its chokepoint, or ends
//! with the namespace when its `tini` does, once its command has.

#![cfg(target_os = "linux")]

use std::error::Error;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use bazhen_capped::{CAPPED_ENV, OWNER_ENV, OWNS_ENV, RUN_ENV, TEST_HOST_MODE_ENV};

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

const UNSHARE_ENV: &str = "BZ_CAPPED_TEST_UNSHARE";
const CAPPED: &str = env!("CARGO_BIN_EXE_bazhen-capped");
/// Far below the 600 s each escapee would sleep: a namespace that ends within it ended them.
const ENDED_WITHIN: Duration = Duration::from_secs(60);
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

#[test]
fn an_owner_kills_what_escapes_its_run_and_what_that_started_and_fails_it() -> Result<()> {
    let scratch = Scratch::new("reap-down")?;
    let dir = scratch.0.to_str().ok_or("path")?;
    // A sleep in a session of its own, which started another: two escapees, the second orphaned
    // to the owner only once the first is killed. The command ends once both are sleeps.
    let script = r#"
        setsid sh -c 'sleep 600 & echo $! > "$0/inner"; exec sleep 600' "$1" &
        echo $! > "$1/outer"
        until [ -s "$1/inner" ] &&
            [ "$(cat "/proc/$(cat "$1/outer")/comm" 2>/dev/null)" = sleep ] &&
            [ "$(cat "/proc/$(cat "$1/inner")/comm" 2>/dev/null)" = sleep ]; do :; done
    "#;
    let argv = capped(&["sh", "-c", script, "sh", dir]);
    let started = Instant::now();
    let out = in_namespace(&scratch, &under_tini(&argv), true)?;
    let took = started.elapsed();
    let err = stderr(&out);
    let pid = |name: &str| -> Result<String> {
        Ok(std::fs::read_to_string(scratch.0.join(name))?
            .trim()
            .to_owned())
    };
    let (outer, inner) = (pid("outer")?, pid("inner")?);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(
        err.contains(&format!(
            "capped: 2 process(es) its command started escaped its run, and it killed them: \
             sleep (pid {outer}), sleep (pid {inner})"
        )),
        "{err}"
    );
    assert!(!err.contains("still run, not stopped"), "{err}");
    assert!(took < ENDED_WITHIN, "{took:?}: {err}");
    Ok(())
}

#[test]
fn what_an_owner_leaves_running_ends_with_its_namespace() -> Result<()> {
    let scratch = Scratch::new("backstop")?;
    let dir = scratch.0.to_str().ok_or("path")?;
    // podman's pause process, as the run reads it from the runtime directory's pause.pid, is a
    // daemon the user shares: the owner neither counts nor kills it. It holds the command's
    // stdout and stderr, so the test's read of them ends only once the namespace has ended it.
    // It is a copy of sh, which runs as whatever it is named, unlike a multi-call binary, and the
    // command ends only once it runs and has started its sleep: a pause process that never ran
    // would hold nothing, and the test would pass for nothing.
    let pause_dir = scratch.runtime()?.join("libpod/tmp");
    // The planted pause.pid is the test's own, never a real runtime directory's.
    assert!(pause_dir.starts_with(&scratch.0), "{}", pause_dir.display());
    std::fs::create_dir_all(&pause_dir)?;
    std::fs::copy("/bin/sh", scratch.0.join("catatonit"))?;
    let script = r#"
        setsid "$1/catatonit" -c 'sleep 600; :' &
        daemon=$!
        echo "$daemon" > "$1/run/libpod/tmp/pause.pid"
        until [ "$(cat "/proc/$daemon/comm" 2>/dev/null)" = catatonit ] &&
            child=$(cat "/proc/$daemon/task/$daemon/children" 2>/dev/null) &&
            [ -n "$child" ] &&
            [ "$(cat "/proc/${child% }/comm" 2>/dev/null)" = sleep ]; do :; done
    "#;
    let argv = capped(&["sh", "-c", script, "sh", dir]);
    let started = Instant::now();
    let out = in_namespace(&scratch, &under_tini(&argv), true)?;
    let took = started.elapsed();
    let err = stderr(&out);
    assert_eq!(out.status.code(), Some(0), "{err}");
    assert!(!err.contains("escaped its run"), "{err}");
    let planted = pause_dir.join("pause.pid").canonicalize()?;
    assert!(
        planted.starts_with(scratch.0.canonicalize()?),
        "{}: {err}",
        planted.display()
    );
    assert!(took < ENDED_WITHIN, "{took:?}: {err}");
    Ok(())
}
