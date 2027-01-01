//! A whole run, as the binary makes it: its caps clamped to the machine, its mode chosen, its
//! command run, and what it did said.

use std::io::Write as _;
use std::path::Path;
use std::time::Duration;

use crate::args::{Cap, Invocation, Kind};
use crate::caps::{
    capped_scope, cgroup_limit, clamp_memory, fallback_watchdog, is_ancestor, read_file,
    slice_memory,
};
use crate::cover::{Cover, Escapes, OWNER_ENV, cover_here, escapes};
use crate::escape::{Subreaper, counts_escapes_here};
use crate::first::go_first;
use crate::helper::output;
use crate::mark::own_mark;
use crate::owned::owned_argv;
use crate::probe::{RunKind, choose_mode, enclosed, probe_systemd};
use crate::report::{Mode, Status, exit_status, report};
use crate::run::{Around, RunError, enclosing_cap, run_in};

/// Names the file a run with a memory kill appends its command to, for falsify to read.
pub const KILLS_ENV: &str = bazhen_rails::CAPPED_KILLS_ENV;

/// Appends the command a memory kill ended, `command` and `args`, to the file at `path`.
fn note_kill(path: &std::ffi::OsStr, command: &str, args: &[String]) -> std::io::Result<()> {
    let line = std::iter::once(command)
        .chain(args.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(" ");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{line}")
}

/// The machine's memory, in bytes: `/proc/meminfo`, or `sysctl` on macOS.
fn total_memory() -> Result<u64, RunError> {
    if cfg!(target_os = "macos") {
        let args = ["-n".to_owned(), "hw.memsize".to_owned()];
        let text = output("sysctl", &args, Duration::from_secs(10))?.unwrap_or_default();
        return Ok(text.trim().parse().unwrap_or(u64::MAX));
    }
    let meminfo = std::fs::read("/proc/meminfo").unwrap_or_default();
    Ok(bazhen_host_guard::scope::mem_total(&meminfo).unwrap_or(u64::MAX))
}

/// The setpriv that can set a parent-death signal: util-linux before 2.33 has no `--pdeathsig`,
/// and would refuse every test with "unknown option", so a dry run decides.
fn setpriv_with_pdeathsig() -> Result<Option<String>, RunError> {
    let Some(path) = ["/usr/bin/setpriv", "/bin/setpriv"]
        .into_iter()
        .find(|p| Path::new(p).exists())
    else {
        return Ok(None);
    };
    let dry = ["--pdeathsig", "KILL", "--", "true"].map(str::to_owned);
    Ok(output(path, &dry, Duration::from_secs(2))?.map(|_| path.to_owned()))
}

fn cores() -> u64 {
    std::thread::available_parallelism().map_or(1, |n| u64::try_from(n.get()).unwrap_or(1))
}

/// The run as a child subreaper, where `wanted`, or why it can't be one.
fn subreaper(wanted: bool) -> (Option<Subreaper>, Option<String>) {
    match wanted.then(Subreaper::start) {
        Some(Ok(reaper)) => (Some(reaper), None),
        Some(Err(why)) => (None, Some(why)),
        None => (None, None),
    }
}

/// The parent of `pid`, or `None` when it has none or can't be read.
fn parent_of(pid: u32) -> Option<u32> {
    let pid = rustix::process::Pid::from_raw(i32::try_from(pid).ok()?)?;
    let parent = bazhen_pid::parent(pid).ok()??;
    u32::try_from(parent.as_raw_pid()).ok()
}

/// Why this process isn't inside a capped run, or `None` when it is: what `capped --enclosed`
/// answers a test runner that may start only inside one. A watchdog `BZ_CAPPED` names counts only
/// as an ancestor of this process, which is alive while its line of parents holds it.
///
/// # Errors
///
/// When the memory can't be read, or the chokepoint refuses to stop a probe that hung.
pub fn enclosed_here(capped: Option<&str>) -> Result<Option<String>, RunError> {
    let this = std::process::id();
    let ancestor = |pid| is_ancestor(pid, parent_of, this);
    let probe_cap = Cap {
        memory: 64 * 1024 * 1024,
        time: Duration::from_secs(10),
    };
    let total = total_memory()?;
    Ok(enclosed(
        || capped_scope(&read_file).is_some(),
        || fallback_watchdog(capped, |_| true, ancestor),
        || probe_systemd(probe_cap, slice_memory(total)),
    )?)
}

/// Runs `invocation`, saying what it did through `say`, and returns how the run ends.
///
/// # Errors
///
/// When the run's signals can't be heard, or the chokepoint refuses a send.
pub fn run(invocation: &Invocation, say: impl Fn(&str)) -> Result<Status, RunError> {
    let test_binary = invocation.kind == Kind::TestBinary;
    // Before anything starts, so all of it inherits the mark.
    go_first(&say);
    let total = total_memory()?;
    let cap = Cap {
        memory: clamp_memory(invocation.cap.memory, total, cgroup_limit(&read_file)),
        ..invocation.cap
    };
    let kind = match (invocation.own_scope, test_binary) {
        (true, _) => RunKind::OwnScope,
        (false, true) => RunKind::TestBinary,
        (false, false) => RunKind::Run,
    };
    let (mode, note) = choose_mode(
        kind,
        || capped_scope(&read_file).is_some(),
        || probe_systemd(cap, slice_memory(total)),
    )?;
    let sandbox = cfg!(target_os = "linux") && !counts_escapes_here();
    let cover = match cover_here(sandbox, mode, note.as_deref(), test_binary) {
        Ok(cover) => cover,
        Err(why) => {
            say(&format!(
                "capped: a run in a sandbox needs a scope of its own or a capped that owns its PID \
                 namespace above it, and has neither: {why}"
            ));
            return Ok(Status::Code(1));
        }
    };
    // Once a run, not once a test process.
    if let Some(note) = note.filter(|_| !test_binary) {
        say(&watchdog_note(&note, cfg!(target_os = "macos")));
    }
    let setpriv = if mode == Mode::Owned && cfg!(target_os = "linux") {
        setpriv_with_pdeathsig()?
    } else {
        None
    };
    let (command, args) = (&invocation.command, &invocation.args);
    let owned = || {
        owned_argv(
            command,
            args,
            cap,
            cfg!(target_os = "linux"),
            setpriv.as_deref(),
            cores(),
        )
    };
    let escapes = escapes(&cover, cfg!(target_os = "linux"));
    // A run, not a test binary: a test process's orphans go to the run around it, which counts
    // them once its own command has gone.
    let (reaper, unseen) = subreaper(!test_binary && escapes != Escapes::Left);
    let mut mark = own_mark();
    if let Cover::Owner(owner) = cover {
        mark.push((OWNER_ENV, owner.into()));
    }
    let ended = run_in(
        mode,
        command,
        args,
        cap,
        !test_binary,
        owned,
        Around::new(&mark, reaper.as_ref()),
    )?;
    let mut ended = ended.unseen_for(unseen);
    // Only an owner holds `Owns`, so only an owner kills what escaped it: the host only counts.
    if let (Escapes::Stopped(owns), Some(reaper)) = (&escapes, &reaper) {
        let stopped = reaper.stop(owns, ended.escaped.take().unwrap_or_default());
        ended.escaped = Some(stopped.left);
        ended.stopping = Some(stopped.stopping);
    }
    let enclosing = if mode == Mode::Through {
        enclosing_cap()
    } else {
        None
    };
    let reported = Cap {
        memory: enclosing.unwrap_or(cap.memory),
        ..cap
    };
    for line in report(&ended, reported, mode, test_binary) {
        say(&line);
    }
    if let Some(path) = std::env::var_os(KILLS_ENV).filter(|_| ended.memory_kills > 0) {
        // A kill falsify can't read would pass it unseen, so the run fails instead.
        if let Err(error) = note_kill(&path, command, args) {
            say(&format!(
                "capped: couldn't note the memory kill in {}: {error}",
                path.to_string_lossy()
            ));
            return Ok(Status::Code(1));
        }
    }
    let (status, why) = exit_status(&ended, invocation);
    if let Some(why) = why {
        say(&format!(
            "capped: the run fails, though its command passed: {why}"
        ));
    }
    Ok(status)
}

fn watchdog_note(note: &str, macos: bool) -> String {
    let note = if macos { "macOS has no systemd" } else { note };
    format!("capped: {note}, so a watchdog checks memory instead")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_the_watchdog_on_a_mac_without_reporting_a_failed_probe() {
        let why = "systemd-run can't say its version";
        assert_eq!(
            watchdog_note(why, true),
            "capped: macOS has no systemd, so a watchdog checks memory instead"
        );
        assert_eq!(
            watchdog_note(why, false),
            "capped: systemd-run can't say its version, so a watchdog checks memory instead"
        );
    }
}
