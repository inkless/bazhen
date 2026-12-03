//! What a run's command started that outlived it outside its group or scope, on Linux: a `setsid`
//! or double-forked daemon, a process in another cgroup or in a `systemd-run --scope`.
//!
//! The run is a child subreaper, so whatever its command orphans comes to it rather than to init.
//! It reaps each adopted child that exits, so none is left a zombie, but never the command, whose
//! group's number has to stay its own until the group's stop is done. At the command's end, its
//! live descendants that the run's own count didn't hold, less the daemons the user shares, have
//! escaped: each is named with its pid and fails the run. On the host none is signalled: nothing
//! proves a pid still names what the run started once the run has let it go. A run that owns its
//! sandbox's PID namespace kills each through the chokepoint, which signals only a child it hasn't
//! reaped, so one that can't be another process.

use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};

use crate::caps::read_file;
use crate::cover::Owns;
use crate::read::stat_comm;
use crate::shared::Shared;

/// Set to 1 in a sandbox, for tests only, so a run there counts what escapes it as a run on the
/// host does. A host counts anyway, and ignores it.
pub const TEST_HOST_MODE_ENV: &str = "BZ_CAPPED_TEST_HOST_MODE";

/// Marks a host that exists to be thrown away, as `bazhen_test_signal::require_sandbox` reads it:
/// that crate signals whatever a test names, so this one can't depend on it, and a test holds the
/// two to one rule.
const DISPOSABLE_HOST_MARKER: &str = "/etc/bazhen-disposable-host";

/// How many times a sweep lists the run's children again: each pass reaps at least one, and a
/// child that exits after the last is reaped at the next SIGCHLD.
const SWEEP_PASSES: usize = 64;

/// How long the probe's own `sh` may take to name the orphan it leaves, and that orphan to end once
/// its pipe closes. Past it the `sh` is stopped through the helper's chokepoint, the orphan is left
/// to the run's sweeps, and the probe fails.
const PROBE_LIMIT: Duration = Duration::from_secs(10);

/// How many times the count walks the run's descendants, at most, for two walks in a row to list
/// the same processes.
const WALK_PASSES: usize = 8;

/// How many times a run that owns its namespace lists its children again as it kills them: each
/// pass kills what the last one orphaned to it.
const STOP_PASSES: usize = 64;

/// How long that run may spend killing what escaped it. Past it, what still runs is named.
const STOP_LIMIT: Duration = Duration::from_secs(10);

/// What a run that owns its namespace did about what escaped it, as far as it knows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stopping {
    /// The escapees it sent a kill, which no longer run.
    pub killed: Vec<Escapee>,
    /// The escapees it sent no kill, which ended before it could.
    pub ended: Vec<Escapee>,
    /// Why it couldn't stop each it couldn't: a kill the chokepoint or the system refused, or a
    /// list of its children it couldn't read, behind which an escapee may still run.
    pub failed: Vec<String>,
}

/// What a run that owns its namespace did about what escaped it, and what still runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped {
    pub stopping: Stopping,
    /// What escaped it and still runs.
    pub left: Vec<Escapee>,
}

/// What a kill of one child came to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kill {
    /// The signal went to it.
    Sent,
    /// It had already exited, so nothing was sent.
    Gone,
    /// Nothing was sent, and why: the target was refused, or the system refused the send.
    Refused(String),
}

/// What `stop_with` did: the children it sent a kill, and why it couldn't stop the rest.
#[derive(Debug, Default, PartialEq, Eq)]
struct Stop {
    sent: Vec<u32>,
    failed: Vec<String>,
}

/// A process the command started that outlived it outside its group or scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Escapee {
    pub pid: u32,
    pub name: String,
}

/// Whether a run here counts what escapes it: on the host, or in a sandbox asked to act as one.
/// The sandbox is the marker, as whether it is a plain file and who owns it: one root owns.
#[must_use]
pub fn counts_escapes(marker: Option<(bool, u32)>, test_host_mode: bool) -> bool {
    marker != Some((true, 0)) || test_host_mode
}

/// The marker at `path`, read without following a link, so a link anyone made to a file root owns
/// doesn't pass for root's marker.
fn marker_at(path: &Path) -> Option<(bool, u32)> {
    std::fs::symlink_metadata(path)
        .ok()
        .map(|m| (m.is_file(), m.uid()))
}

/// Whether a run here counts what escapes it (`counts_escapes`), with this host's marker and this
/// process's own `BZ_CAPPED_TEST_HOST_MODE`.
#[must_use]
pub fn counts_escapes_here() -> bool {
    cfg!(target_os = "linux")
        && counts_escapes(
            marker_at(Path::new(DISPOSABLE_HOST_MARKER)),
            std::env::var_os(TEST_HOST_MODE_ENV).is_some_and(|v| v == "1"),
        )
}

/// A process's children, `None` when the process is gone, or why they can't be read.
pub(crate) type Listing = Result<Option<Vec<u32>>, String>;

/// The children a process's threads, `tasks`, list, as `read` reads each (`children_in`), or
/// `None` when its threads can't be listed because it is gone.
fn listing(tasks: io::Result<Vec<String>>, read: impl Fn(&str) -> io::Result<String>) -> Listing {
    match tasks {
        Err(e) if crate::cover::gone(&e) => Ok(None),
        tasks => crate::cover::children_in(tasks, read).map(Some),
    }
}

/// The children of `pid`, from each of its threads' `children` file (`listing`).
pub(crate) fn children_listed(pid: u32) -> Listing {
    let tasks = std::fs::read_dir(format!("/proc/{pid}/task")).and_then(|dir| {
        dir.map(|task| task.map(|t| t.file_name().to_string_lossy().into_owned()))
            .collect()
    });
    listing(tasks, |task| {
        std::fs::read_to_string(format!("/proc/{pid}/task/{task}/children"))
    })
}

/// The run's own children, from `listed`, its listing as process `own`: one gone, which a live
/// process can't be, is a list it can't read.
fn own_children(own: u32, listed: Listing) -> Result<Vec<u32>, String> {
    listed
        .and_then(|children| children.ok_or_else(|| format!("its /proc/{own} is gone")))
        .map_err(|why| format!("it can't list its own children: {why}"))
}

/// `pid`'s `/proc/<pid>/<file>`, read whole.
pub(crate) fn read_proc(pid: u32, file: &str) -> std::io::Result<String> {
    std::fs::read(format!("/proc/{pid}/{file}"))
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// `pid`'s `/proc/<pid>/<file>`, `None` when the process is gone, or why it can't be read.
pub(crate) fn proc_file(pid: u32, file: &str) -> Result<Option<String>, String> {
    match read_proc(pid, file) {
        Ok(text) => Ok(Some(text)),
        Err(e) if crate::cover::gone(&e) => Ok(None),
        Err(e) => Err(format!("it can't read /proc/{pid}/{file}: {e}")),
    }
}

/// Checks that `pid`, which `parent`'s list of children named and whose `/proc` entry then read as
/// gone, has gone: `parent` no longer lists it. One still listed is alive, and `/proc` hides it
/// from this user (hidepid), as it hides a process this user can't ptrace, such as sudo's.
///
/// The kernel takes a process out of its parent's children and out of `/proc` together, in
/// `__unhash_process` (`kernel/exit.c`), which `release_task` calls with `tasklist_lock` held for
/// write. `get_children_pid` (`fs/proc/array.c`) reads a children list under the same lock, so a
/// list read after the entry was found gone no longer names a process that has gone.
///
/// A hidden process whose parent exits between the two reads is re-parented, so the second list
/// no longer names it and it reads as gone. The escape count's next walk finds it under its new
/// parent. The memory watchdog walks only down from its command, so it misses it.
///
/// # Errors
///
/// That `pid` is hidden, or why `parent`'s children can't be listed again.
pub(crate) fn gone_from(
    pid: u32,
    parent: u32,
    children: impl Fn(u32) -> Listing,
) -> Result<(), String> {
    match children(parent) {
        Ok(Some(listed)) if listed.contains(&pid) => Err(format!(
            "/proc hides process {pid}, which process {parent} still lists, from it (hidepid)"
        )),
        Ok(_) => Ok(()),
        Err(why) => Err(format!("it can't list process {parent}'s children: {why}")),
    }
}

/// Reaps each child `list` names but those `keep` holds, as `reap` reaps one and says whether it
/// had exited, listing again until a pass reaps none or `SWEEP_PASSES` have run.
fn sweep_with(list: impl Fn() -> Vec<u32>, keep: &[u32], mut reap: impl FnMut(u32) -> bool) {
    for _ in 0..SWEEP_PASSES {
        let reaped = list()
            .into_iter()
            .filter(|pid| !keep.contains(pid))
            .filter(|&pid| reap(pid))
            .count();
        if reaped == 0 {
            return;
        }
    }
}

/// Kills each child `list` names but a daemon `shared` says the user shares, through `kill`, and
/// waits for `reap` to say each is gone; what that orphans comes to the run, so it lists again,
/// until a pass finds none, `STOP_PASSES` have run, or `deadline` has passed. A child whose kill
/// was refused isn't waited for, nor sent another. A list it can't read ends it, said in `failed`.
fn stop_with(
    list: impl Fn() -> Result<Vec<u32>, String>,
    shared: impl Fn(u32) -> bool,
    mut kill: impl FnMut(u32) -> Kill,
    mut reap: impl FnMut(u32) -> bool,
    deadline: Instant,
) -> Stop {
    let mut stop = Stop::default();
    let mut refused: Vec<u32> = Vec::new();
    for _ in 0..STOP_PASSES {
        if Instant::now() >= deadline {
            return stop;
        }
        let listed = match list() {
            Ok(listed) => listed,
            Err(why) => {
                stop.failed.push(why);
                return stop;
            }
        };
        let mut waiting: Vec<u32> = listed
            .into_iter()
            .filter(|&pid| !shared(pid) && !refused.contains(&pid))
            .collect();
        if waiting.is_empty() {
            return stop;
        }
        for &pid in &waiting {
            match kill(pid) {
                Kill::Sent => stop.sent.push(pid),
                Kill::Gone => {}
                Kill::Refused(why) => {
                    stop.failed.push(why);
                    refused.push(pid);
                }
            }
        }
        waiting.retain(|pid| !refused.contains(pid));
        while !waiting.is_empty() && Instant::now() < deadline {
            waiting.retain(|&pid| !reap(pid));
            if !waiting.is_empty() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
    stop
}

/// Kills the child `pid` through the chokepoint, which checks it is one this process hasn't
/// reaped. One it refuses is said to be, never waited for.
fn kill_child(pid: u32) -> Kill {
    let Some(target) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return Kill::Refused(format!(
            "refusing to signal process {pid}: it is no process's"
        ));
    };
    killed(bazhen_host_guard::signal_child(
        target,
        rustix::process::Signal::KILL,
    ))
}

/// What the chokepoint's answer to a kill says.
fn killed(answer: Result<bool, bazhen_host_guard::Error>) -> Kill {
    match answer {
        Ok(true) => Kill::Sent,
        Ok(false) => Kill::Gone,
        Err(refused) => Kill::Refused(refused.to_string()),
    }
}

/// Reaps `pid` if it has exited, without waiting: whether it is gone, reaped now or no child of
/// this process's.
fn reap_gone(pid: u32) -> bool {
    let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return true;
    };
    let exited = WaitIdOptions::EXITED | WaitIdOptions::NOHANG;
    matches!(waitid(WaitId::Pid(pid), exited), Ok(Some(_)) | Err(_))
}

/// Reaps `pid` if it has exited, without waiting: whether it was.
fn reap_exited(pid: u32) -> bool {
    let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return false;
    };
    let exited = WaitIdOptions::EXITED | WaitIdOptions::NOHANG;
    matches!(waitid(WaitId::Pid(pid), exited), Ok(Some(_)))
}

/// What one walk of the run's descendants found: its escapees, and every pid a list it read
/// named, sorted, whether it read as running, exited, gone or shared.
struct Walk {
    escaped: Vec<Escapee>,
    listed: Vec<u32>,
}

/// The live descendants of `own` that `counted` says the run's own count didn't hold, each named
/// from its `stat` as `stat` reads it, in the tree's order, each before what it started. A process
/// gone (`gone_from`) or ended is skipped, and so is a daemon `shared` says the user shares, with
/// everything below it. A process `counted` holds isn't one, but what it started may be.
///
/// A process that exits as the walk goes hands its children to the nearest subreaper, or to a
/// sibling thread, whose list may already have been read. So the walk is run again until two in a
/// row list the same pids, at most `WALK_PASSES` times. The run reaps nothing as it counts, so
/// each exited process stays listed, and a chain of exits keeps the lists apart until its end is
/// found.
///
/// # Errors
///
/// Why it can't read a list of children or a `stat` of a process that isn't gone, that `/proc`
/// hides a process its parent still lists, or that what
/// it lists kept changing through every walk, with what the last walk named: an escapee may be
/// behind either.
fn escapees_in(
    own: u32,
    children: impl Fn(u32) -> Listing,
    stat: impl Fn(u32) -> Result<Option<String>, String>,
    counted: impl Fn(u32, &str) -> bool,
    mut shared: impl FnMut(u32, &str) -> bool,
) -> Result<Vec<Escapee>, String> {
    let mut last: Option<Walk> = None;
    for _ in 0..WALK_PASSES {
        let walk = walk(own, &children, &stat, &counted, &mut shared)?;
        if last.as_ref().is_some_and(|last| last.listed == walk.listed) {
            return Ok(walk.escaped);
        }
        last = Some(walk);
    }
    let named = last
        .map(|last| last.escaped)
        .filter(|escaped| !escaped.is_empty())
        .map_or_else(String::new, |escaped| {
            format!("; its last walk named {}", crate::report::named(&escaped))
        });
    Err(format!(
        "what it started kept changing through {WALK_PASSES} walks of it{named}"
    ))
}

/// One walk of `escapees_in`.
fn walk(
    own: u32,
    children: &impl Fn(u32) -> Listing,
    stat: &impl Fn(u32) -> Result<Option<String>, String>,
    counted: &impl Fn(u32, &str) -> bool,
    shared: &mut impl FnMut(u32, &str) -> bool,
) -> Result<Walk, String> {
    let mut escaped = Vec::new();
    let mut listed = Vec::new();
    let mut next: Vec<(u32, u32)> = own_children(own, children(own))?
        .into_iter()
        .rev()
        .map(|pid| (pid, own))
        .collect();
    while let Some((pid, parent)) = next.pop() {
        if pid == own || listed.contains(&pid) {
            continue;
        }
        listed.push(pid);
        let Some(text) = stat(pid)? else {
            gone_from(pid, parent, children)?;
            continue;
        };
        if bazhen_pid::stat::has_ended(text.as_bytes()) {
            continue;
        }
        let name = stat_comm(&text);
        if shared(pid, &name) {
            continue;
        }
        if !counted(pid, &text) {
            escaped.push(Escapee { pid, name });
        }
        let below = children(pid)
            .map_err(|why| format!("it can't list process {pid}'s children: {why}"))?
            .unwrap_or_default();
        next.extend(below.into_iter().rev().map(|child| (child, pid)));
    }
    listed.sort_unstable();
    Ok(Walk { escaped, listed })
}

/// `TracerPid` in a `/proc/<pid>/status`.
#[must_use]
pub fn tracer_pid(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("TracerPid:"))
        .and_then(|pid| whole_number(pid.trim_matches([' ', '\t'])))
}

/// `text` as a pid when it is ASCII digits alone, with no sign, space or other mark.
#[must_use]
pub fn whole_number(text: &str) -> Option<u32> {
    digits_of(text)
}

/// `text` as a `T` when it is ASCII digits alone, with no sign, space or other mark.
pub(crate) fn digits_of<T: std::str::FromStr>(text: &str) -> Option<T> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// This process made a child subreaper, its probe passed: what its command orphans comes to it.
#[derive(Debug)]
pub struct Subreaper {
    own: u32,
}

impl Subreaper {
    /// Makes this process a child subreaper and probes that it took: an orphan comes to it, its
    /// `/proc` is its own PID namespace's, no tracer sits above it, and the kernel lists its
    /// children.
    ///
    /// # Errors
    ///
    /// Why the run can't see what leaves it here.
    pub fn start() -> Result<Self, String> {
        start_with(Self::proved)
    }

    /// This process as the subreaper `own`, once `/proc`, its tracer and the probe prove it adopts.
    fn proved(own: u32) -> Result<Self, String> {
        let stat = read_file("/proc/self/stat").unwrap_or_default();
        if bazhen_pid::stat::own_pid(stat.as_bytes()).map(i32::unsigned_abs) != Some(own) {
            return Err("its /proc is another PID namespace's".to_owned());
        }
        let status = read_file("/proc/self/status").unwrap_or_default();
        match tracer_pid(&status) {
            Some(0) => {}
            Some(tracer) => return Err(format!("process {tracer} traces it")),
            None => return Err("its /proc/self/status names no TracerPid".to_owned()),
        }
        let reaper = Self { own };
        reaper.probe()?;
        Ok(reaper)
    }

    /// Orphans a `cat` that waits on a pipe this process holds, and checks that the kernel made it
    /// this process's child and lists it so. No timing: the kernel reparents an orphan before its
    /// parent's exit is reported, and the `cat` lives until the pipe closes.
    fn probe(&self) -> Result<(), String> {
        let deadline = Instant::now() + PROBE_LIMIT;
        let mut sh = Command::new("/bin/sh")
            .args(["-c", "exec 3<&0; /bin/cat <&3 >/dev/null 2>&1 & echo $!"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("its probe couldn't start sh: {e}"))?;
        let held = sh.stdin.take();
        let said = sh
            .stdout
            .take()
            .and_then(|mut out| crate::helper::read_within(&mut out, deadline));
        let left = deadline.saturating_duration_since(Instant::now());
        match crate::helper::reap_within(&mut sh, left) {
            Ok(false) => {}
            Ok(true) => return Err("its probe's sh ran past its limit".to_owned()),
            Err(e) => return Err(format!("its probe's sh ran past its limit: {e}")),
        }
        let said = said.as_deref().unwrap_or_default();
        let orphan = whole_number(said.strip_suffix('\n').unwrap_or(said));
        let adopted = orphan
            .and_then(|pid| i32::try_from(pid).ok())
            .and_then(Pid::from_raw)
            .map(|pid| {
                let look = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
                waitid(WaitId::Pid(pid), look).is_ok()
            });
        let listed = own_children(self.own, children_listed(self.own));
        drop(held);
        if let Some(pid) = orphan.and_then(|p| i32::try_from(p).ok().and_then(Pid::from_raw)) {
            // The pipe has closed, so the cat ends now; it is this process's to reap. One that
            // doesn't end in time is left to the run's sweeps, sent nothing.
            let reap = WaitIdOptions::EXITED | WaitIdOptions::NOHANG;
            while matches!(waitid(WaitId::Pid(pid), reap), Ok(None)) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        match (adopted, listed) {
            (None, _) => Err("its probe's sh named no orphan".to_owned()),
            (Some(false), _) => Err("an orphan its probe left didn't come to it".to_owned()),
            (Some(true), Err(why)) => Err(why),
            (Some(true), Ok(children)) if orphan.is_some_and(|pid| children.contains(&pid)) => {
                Ok(())
            }
            (Some(true), Ok(_)) => {
                Err("the kernel doesn't list its children (CONFIG_PROC_CHILDREN)".to_owned())
            }
        }
    }

    /// Reaps each adopted child that has exited, but never one `keep` holds: the command, whose
    /// end is only peeked at until its group's stop is done. Called only from a run's own loop,
    /// between its helpers, each of which is waited for inline, so none is ever reaped here.
    pub fn sweep(&self, keep: &[u32]) {
        // A list it can't read reaps nothing this pass: a sweep only reaps, and the count of what
        // escaped reads the list again and fails the run on it.
        sweep_with(
            || own_children(self.own, children_listed(self.own)).unwrap_or_default(),
            keep,
            reap_exited,
        );
    }

    /// What escaped the run: its live descendants that `counted` says its own count didn't hold,
    /// less the daemons the user shares.
    ///
    /// # Errors
    ///
    /// Why it can't read a list of children or a process it needs to see them all.
    pub fn escaped(&self, counted: impl Fn(u32, &str) -> bool) -> Result<Vec<Escapee>, String> {
        let runtime = crate::shared::runtime_dir();
        let shared = Shared::new(
            &read_file,
            &crate::shared::fd_links,
            &crate::shared::list_gpg_dirs,
            runtime,
        );
        escapees_in(
            self.own,
            children_listed,
            |pid| proc_file(pid, "stat"),
            counted,
            |pid, name| shared.is_shared(pid, name),
        )
    }
}

impl Subreaper {
    /// Kills what escaped a run that `owns` its PID namespace: each child it adopted but a daemon
    /// the user shares, and what each orphans in turn, within `STOP_LIMIT`. Then names which of
    /// `escaped` it killed and what escaped it and still runs.
    #[must_use]
    pub fn stop(&self, _owns: &Owns, escaped: Vec<Escapee>) -> Stopped {
        let shared = Shared::new(
            &read_file,
            &crate::shared::fd_links,
            &crate::shared::list_gpg_dirs,
            crate::shared::runtime_dir(),
        );
        let is_shared = |pid: u32| {
            read_file(&format!("/proc/{pid}/stat"))
                .is_some_and(|text| shared.is_shared(pid, &stat_comm(&text)))
        };
        let deadline = Instant::now() + STOP_LIMIT;
        let stop = stop_with(
            || own_children(self.own, children_listed(self.own)),
            is_shared,
            kill_child,
            reap_gone,
            deadline,
        );
        let (left, unread) = match self.escaped(|_, _| false) {
            Ok(left) => (left, None),
            Err(why) => (Vec::new(), Some(why)),
        };
        stopped(stop, escaped, left, unread)
    }
}

/// What a stop of `escaped` came to, with `left` still running after it and `unread`, if set, why
/// what still runs couldn't be read once it was done: then what it names as still running may be
/// short.
fn stopped(
    stop: Stop,
    escaped: Vec<Escapee>,
    left: Vec<Escapee>,
    unread: Option<String>,
) -> Stopped {
    let (killed, ended) = escaped
        .into_iter()
        .filter(|e| !left.iter().any(|l| l.pid == e.pid))
        .partition(|e| stop.sent.contains(&e.pid));
    let mut failed = stop.failed;
    failed.extend(unread.map(|why| format!("{why}, so what still runs may be more")));
    Stopped {
        stopping: Stopping {
            killed,
            ended,
            failed,
        },
        left,
    }
}

/// Makes this process a child subreaper, then has `proved` check, for its own pid, that it adopts.
/// One that fails leaves it no subreaper, so what it couldn't count goes on to init, reaped there,
/// not kept here a zombie for the rest of the run.
fn start_with(proved: impl FnOnce(u32) -> Result<Subreaper, String>) -> Result<Subreaper, String> {
    set_subreaper(true).map_err(|e| format!("it couldn't become a child subreaper: {e}"))?;
    let started = proved(rustix::process::getpid().as_raw_pid().unsigned_abs());
    if started.is_err()
        && let Err(e) = set_subreaper(false)
    {
        return Err(format!(
            "{}, and it couldn't stop being a child subreaper: {e}",
            started.err().unwrap_or_default()
        ));
    }
    started
}

fn set_subreaper(on: bool) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        rustix::process::set_child_subreaper(on.then(rustix::process::getpid))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let _ = on;
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    use super::*;

    /// Whether this process is a child subreaper.
    fn is_subreaper() -> bool {
        #[cfg(target_os = "linux")]
        {
            rustix::process::child_subreaper().is_ok_and(|pid| pid.is_some())
        }
        #[cfg(target_os = "macos")]
        {
            false
        }
    }

    /// A start whose proof fails leaves this process no subreaper, as it found it. Each test runs
    /// in a process of its own, which no other test makes one.
    #[test]
    fn a_start_that_cant_prove_it_adopts_leaves_the_process_no_subreaper() {
        let before = is_subreaper();
        let failed = start_with(|_| Err("no".to_owned()));
        assert_eq!(
            (before, failed.err().is_some(), is_subreaper()),
            (false, true, false)
        );
    }

    #[test]
    fn takes_a_pid_only_as_digits_alone() {
        assert_eq!(
            ["42", "+42", " 42", "42 ", "", "-1", "4294967296", "0"].map(whole_number),
            [Some(42), None, None, None, None, None, None, Some(0)]
        );
    }

    #[test]
    fn counts_on_the_host_and_in_a_sandbox_only_when_asked_to_act_as_one() {
        let root_file = Some((true, 0));
        assert_eq!(
            [
                counts_escapes(None, false),
                counts_escapes(Some((true, 1000)), false),
                counts_escapes(Some((false, 0)), false),
                counts_escapes(root_file, false),
                counts_escapes(root_file, true),
                counts_escapes(None, true),
            ],
            [true, true, true, false, true, true]
        );
    }

    #[test]
    fn reads_the_sandbox_marker_the_test_crate_reads() {
        assert_eq!(
            DISPOSABLE_HOST_MARKER,
            bazhen_test_signal::DISPOSABLE_HOST_MARKER
        );
        assert_eq!(
            marker_at(Path::new(DISPOSABLE_HOST_MARKER)) == Some((true, 0)),
            bazhen_test_signal::require_sandbox().is_ok()
        );
    }

    #[test]
    fn never_reaps_a_kept_child_and_lists_again_until_a_pass_reaps_none() {
        // 5 exits once 9 has been reaped, as a child's own child ends with it.
        let exited = RefCell::new(vec![3, 9]);
        let listed = RefCell::new(vec![3, 5, 9]);
        let tried = RefCell::new(Vec::new());
        sweep_with(
            || listed.borrow().clone(),
            &[3],
            |pid| {
                tried.borrow_mut().push(pid);
                let was = exited.borrow().contains(&pid);
                if was {
                    listed.borrow_mut().retain(|&p| p != pid);
                    if pid == 9 {
                        exited.borrow_mut().push(5);
                    }
                }
                was
            },
        );
        assert_eq!(*tried.borrow(), [5, 9, 5]);
        assert_eq!(*listed.borrow(), [3]);
    }

    /// A process tree under pid 1, the run: each pid's parent, and whether it has died unreaped.
    /// A kill orphans the killed one's children to the run.
    struct Orphans(RefCell<HashMap<u32, (u32, bool)>>);

    impl Orphans {
        fn new(parents: &[(u32, u32)]) -> Self {
            Self(RefCell::new(
                parents
                    .iter()
                    .map(|&(pid, parent)| (pid, (parent, false)))
                    .collect(),
            ))
        }

        fn children(&self) -> Vec<u32> {
            let mut kids: Vec<u32> = self
                .0
                .borrow()
                .iter()
                .filter(|(_, (parent, _))| *parent == 1)
                .map(|(&p, _)| p)
                .collect();
            kids.sort_unstable();
            kids
        }

        fn kill(&self, pid: u32) {
            let mut tree = self.0.borrow_mut();
            if let Some(entry) = tree.get_mut(&pid) {
                entry.1 = true;
            }
            for (parent, _) in tree.values_mut() {
                if *parent == pid {
                    *parent = 1;
                }
            }
        }

        fn reap(&self, pid: u32) -> bool {
            let mut tree = self.0.borrow_mut();
            if tree.get(&pid).is_some_and(|&(_, dead)| dead) {
                tree.remove(&pid);
                true
            } else {
                false
            }
        }
    }

    #[test]
    fn kills_each_child_and_what_each_orphans_but_never_a_shared_daemon_or_its_children() {
        // 10 started 11, which started 12; 20 is a daemon the user shares, which started 21.
        let tree = Orphans::new(&[(10, 1), (11, 10), (12, 11), (20, 1), (21, 20)]);
        let stop = stop_with(
            || Ok(tree.children()),
            |pid| pid == 20,
            |pid| {
                tree.kill(pid);
                Kill::Sent
            },
            |pid| tree.reap(pid),
            Instant::now() + Duration::from_secs(60),
        );
        assert_eq!(
            (stop.sent, stop.failed, tree.children()),
            (vec![10, 11, 12], Vec::<String>::new(), vec![20])
        );
    }

    #[test]
    fn kills_for_its_passes_at_most_and_nothing_once_its_time_is_up() {
        let next = Cell::new(100);
        let passes = Cell::new(0);
        stop_with(
            || Ok(vec![next.get()]),
            |_| false,
            |_| {
                passes.set(passes.get() + 1);
                Kill::Sent
            },
            |_| {
                next.set(next.get() + 1);
                true
            },
            Instant::now() + Duration::from_secs(60),
        );
        let late = Cell::new(0);
        stop_with(
            || Ok(vec![7]),
            |_| false,
            |_| {
                late.set(late.get() + 1);
                Kill::Sent
            },
            |_| true,
            Instant::now(),
        );
        assert_eq!((passes.get(), late.get()), (STOP_PASSES, 0));
    }

    #[test]
    fn stops_waiting_for_a_child_that_never_dies_once_its_time_is_up() {
        // 7 is sent a kill and is never reaped. The wait ends at the deadline: a reap asked for
        // well past it is one the wait should never have made.
        let deadline = Instant::now() + Duration::from_millis(20);
        let stop = stop_with(
            || Ok(vec![7]),
            |_| false,
            |_| Kill::Sent,
            |_| {
                assert!(
                    Instant::now() < deadline + Duration::from_secs(1),
                    "it waited past its deadline"
                );
                false
            },
            deadline,
        );
        assert_eq!(stop.sent, vec![7]);
    }

    #[test]
    fn says_why_a_kill_was_refused_and_neither_waits_for_nor_kills_that_child_again() {
        // 7's kill is refused, and 7 stays listed; 8's is sent, and 8 ends.
        let tree = Orphans::new(&[(7, 1), (8, 1)]);
        let kills = RefCell::new(Vec::new());
        let stop = stop_with(
            || Ok(tree.children()),
            |_| false,
            |pid| {
                kills.borrow_mut().push(pid);
                if pid == 7 {
                    return Kill::Refused("refusing to signal process 7: why".to_owned());
                }
                tree.kill(pid);
                Kill::Sent
            },
            |pid| {
                assert_ne!(pid, 7, "it waited for a child whose kill was refused");
                tree.reap(pid)
            },
            Instant::now() + Duration::from_secs(60),
        );
        assert_eq!(
            (stop, kills.into_inner()),
            (
                Stop {
                    sent: vec![8],
                    failed: vec!["refusing to signal process 7: why".to_owned()],
                },
                vec![7, 8]
            )
        );
    }

    #[test]
    fn ends_on_a_list_of_its_children_it_cant_read_and_says_why() {
        let stop = stop_with(
            || Err("it can't list its threads: denied".to_owned()),
            |_| false,
            |_| Kill::Sent,
            |_| true,
            Instant::now() + Duration::from_secs(60),
        );
        assert_eq!(
            stop,
            Stop {
                sent: vec![],
                failed: vec!["it can't list its threads: denied".to_owned()],
            }
        );
    }

    #[test]
    fn reads_the_chokepoints_answer_as_sent_gone_or_refused() {
        let target = bazhen_host_guard::Target::Process(Pid::from_raw(7).unwrap());
        let refused = bazhen_host_guard::Error::Unsafe {
            target,
            why: bazhen_host_guard::Unsafe::Reaped,
        };
        let failed = bazhen_host_guard::Error::Os {
            target,
            source: rustix::io::Errno::PERM,
        };
        assert_eq!(
            [Ok(true), Ok(false), Err(refused), Err(failed)].map(killed),
            [
                Kill::Sent,
                Kill::Gone,
                Kill::Refused(refused.to_string()),
                Kill::Refused(failed.to_string()),
            ]
        );
    }

    #[test]
    fn names_as_killed_only_an_escapee_it_sent_a_kill_and_one_that_ended_apart() {
        let escaped = vec![
            Escapee {
                pid: 10,
                name: "sleep".to_owned(),
            },
            Escapee {
                pid: 11,
                name: "own".to_owned(),
            },
            Escapee {
                pid: 12,
                name: "stuck".to_owned(),
            },
        ];
        let stop = Stop {
            sent: vec![10, 12],
            failed: vec!["refused".to_owned()],
        };
        let left = vec![Escapee {
            pid: 12,
            name: "stuck".to_owned(),
        }];
        let unread = Some("it can't list its threads: denied".to_owned());
        assert_eq!(
            stopped(stop, escaped, left.clone(), unread),
            Stopped {
                stopping: Stopping {
                    killed: vec![Escapee {
                        pid: 10,
                        name: "sleep".to_owned()
                    }],
                    ended: vec![Escapee {
                        pid: 11,
                        name: "own".to_owned()
                    }],
                    failed: vec![
                        "refused".to_owned(),
                        "it can't list its threads: denied, so what still runs may be more"
                            .to_owned(),
                    ],
                },
                left,
            }
        );
    }

    #[test]
    fn stops_listing_after_its_passes_however_many_children_keep_ending() {
        let passes = RefCell::new(0);
        sweep_with(
            || {
                *passes.borrow_mut() += 1;
                vec![7]
            },
            &[],
            |_| true,
        );
        assert_eq!(*passes.borrow(), SWEEP_PASSES);
    }

    /// A tree of `(pid, parent, state, name, group)`.
    struct Tree(Vec<(u32, u32, &'static str, &'static str, u32)>);

    impl Tree {
        /// A process's children, `None` when it isn't in the tree, as one gone.
        fn children(&self, pid: u32) -> Option<Vec<u32>> {
            self.0.iter().any(|row| row.0 == pid).then(|| {
                self.0
                    .iter()
                    .filter(|row| row.1 == pid)
                    .map(|row| row.0)
                    .collect()
            })
        }

        /// A process's `stat`, of one thread, `None` when it isn't in the tree, as one gone.
        fn stat(&self, pid: u32) -> Option<String> {
            self.0
                .iter()
                .find(|row| row.0 == pid)
                .map(|row| stat_line(row.0, row.3, row.2, row.1, row.4, 1))
        }

        /// `pid` exits: it reads `Z`, and its children go to `reaper`.
        fn exit(&mut self, pid: u32, reaper: u32) {
            for row in &mut self.0 {
                if row.0 == pid {
                    row.2 = "Z";
                }
                if row.1 == pid {
                    row.1 = reaper;
                }
            }
        }
    }

    /// A `stat` line of `pid`, named `name`, in `state` under `parent`, its group and session
    /// `group`, with `threads` threads.
    fn stat_line(
        pid: u32,
        name: &str,
        state: &str,
        parent: u32,
        group: u32,
        threads: u32,
    ) -> String {
        format!(
            "{pid} ({name}) {state} {parent} {group} {group} 0 -1 0 0 0 0 0 0 0 0 0 20 0 {threads} 0 0"
        )
    }

    fn escapee(pid: u32, name: &str) -> Escapee {
        Escapee {
            pid,
            name: name.to_owned(),
        }
    }

    fn in_group(stat: &str, group: u32) -> bool {
        crate::read::stat_in_group(stat, group)
    }

    #[test]
    fn names_each_live_descendant_outside_the_count_in_the_trees_order() {
        let tree = Tree(vec![
            (100, 1, "S", "capped", 100),
            // The command's group: counted, but its setsid'd child escapes.
            (200, 100, "Z", "sh", 200),
            (201, 100, "S", "node", 200),
            (300, 201, "S", "tmux", 300),
            (301, 300, "S", "bash", 301),
            // Orphaned to the run, and one exited.
            (400, 100, "S", "sleep", 400),
            (401, 100, "Z", "sleep", 401),
        ]);
        let found = escapees_in(
            100,
            |p| Ok(tree.children(p)),
            |p| Ok(tree.stat(p)),
            |_, stat| in_group(stat, 200),
            |_, _| false,
        );
        assert_eq!(
            found,
            Ok(vec![
                escapee(300, "tmux"),
                escapee(301, "bash"),
                escapee(400, "sleep")
            ])
        );
    }

    #[test]
    fn leaves_out_a_shared_daemon_and_everything_below_it_and_a_process_gone() {
        let tree = Tree(vec![
            (100, 1, "S", "capped", 100),
            (500, 100, "S", "gpg-agent", 500),
            (501, 500, "S", "scdaemon", 500),
            (600, 100, "S", "gpg-agent", 600),
        ]);
        // 700 is listed, then reaped before its `stat` is read: no list names it after that.
        let gone = 700;
        let reaped = Cell::new(false);
        let shared_asked = RefCell::new(HashMap::new());
        let found = escapees_in(
            100,
            |p| {
                let mut c = tree.children(p);
                if p == 100
                    && !reaped.get()
                    && let Some(c) = &mut c
                {
                    c.push(gone);
                }
                Ok(c)
            },
            |p| {
                reaped.set(reaped.get() || p == gone);
                Ok(tree.stat(p))
            },
            |_, _| false,
            |pid, name| {
                shared_asked.borrow_mut().insert(pid, name.to_owned());
                pid == 500
            },
        );
        assert_eq!(found, Ok(vec![escapee(600, "gpg-agent")]));
        assert!(!shared_asked.borrow().contains_key(&501));
    }

    #[test]
    fn fails_when_it_cant_list_its_own_children() {
        let tree = Tree(vec![
            (100, 1, "S", "capped", 100),
            (400, 100, "S", "sleep", 400),
        ]);
        let count = |own: Option<Listing>| {
            escapees_in(
                100,
                |p| match (p, &own) {
                    (100, Some(listed)) => listed.clone(),
                    _ => Ok(tree.children(p)),
                },
                |p| Ok(tree.stat(p)),
                |_, _| false,
                |_, _| false,
            )
        };
        assert_eq!(
            [
                count(None),
                count(Some(Err("it can't list its threads: denied".to_owned()))),
                count(Some(Ok(None))),
            ],
            [
                Ok(vec![escapee(400, "sleep")]),
                Err("it can't list its own children: it can't list its threads: denied".to_owned()),
                Err("it can't list its own children: its /proc/100 is gone".to_owned()),
            ]
        );
    }

    #[test]
    fn fails_on_a_descendant_it_cant_read_but_skips_one_gone() {
        let tree = Tree(vec![
            (100, 1, "S", "capped", 100),
            (400, 100, "S", "sh", 400),
            (401, 400, "S", "sleep", 401),
        ]);
        let count = |listed: Option<Listing>, stat: Option<Result<Option<String>, String>>| {
            escapees_in(
                100,
                |p| match (p, &listed) {
                    (400, Some(listed)) => listed.clone(),
                    _ => Ok(tree.children(p)),
                },
                |p| match (p, &stat) {
                    (401, Some(stat)) => stat.clone(),
                    _ => Ok(tree.stat(p)),
                },
                |_, _| false,
                |_, _| false,
            )
        };
        assert_eq!(
            [
                count(None, None),
                count(Some(Err("denied".to_owned())), None),
                count(
                    None,
                    Some(Err("it can't read /proc/401/stat: denied".to_owned()))
                ),
                count(Some(Ok(None)), None),
            ],
            [
                Ok(vec![escapee(400, "sh"), escapee(401, "sleep")]),
                Err("it can't list process 400's children: denied".to_owned()),
                Err("it can't read /proc/401/stat: denied".to_owned()),
                Ok(vec![escapee(400, "sh")]),
            ]
        );
    }

    #[test]
    fn fails_on_a_process_proc_hides_that_its_parent_still_lists_but_skips_one_reaped() {
        let count = |hidden: u32, reaped: bool| {
            let tree = RefCell::new(Tree(vec![
                (100, 1, "S", "capped", 100),
                (400, 100, "S", "sh", 400),
                (401, 400, "S", "sudo", 401),
            ]));
            escapees_in(
                100,
                |p| Ok(tree.borrow().children(p)),
                |p| {
                    if p != hidden {
                        return Ok(tree.borrow().stat(p));
                    }
                    if reaped {
                        tree.borrow_mut().0.retain(|row| row.0 != p);
                    }
                    Ok(None)
                },
                |_, _| false,
                |_, _| false,
            )
        };
        assert_eq!(
            [count(401, false), count(400, false), count(401, true)],
            [
                Err(
                    "/proc hides process 401, which process 400 still lists, from it (hidepid)"
                        .to_owned()
                ),
                Err(
                    "/proc hides process 400, which process 100 still lists, from it (hidepid)"
                        .to_owned()
                ),
                Ok(vec![escapee(400, "sh")]),
            ]
        );
    }

    #[test]
    fn takes_a_process_read_as_gone_as_gone_only_once_its_parent_is_listed_again_without_it() {
        assert_eq!(
            [
                gone_from(401, 400, |_| Ok(Some(vec![402]))),
                gone_from(401, 400, |_| Ok(None)),
                gone_from(401, 400, |_| Err("denied".to_owned())),
            ],
            [
                Ok(()),
                Ok(()),
                Err("it can't list process 400's children: denied".to_owned()),
            ]
        );
    }

    #[test]
    fn tells_a_process_gone_from_a_list_it_cant_read() {
        let read = |task: &str| match task {
            "1" => Ok("7 8 ".to_owned()),
            _ => Err(io::Error::from(io::ErrorKind::PermissionDenied)),
        };
        let threads = |e: io::Error| listing(Err(e), read);
        assert_eq!(
            [
                listing(Ok(vec!["1".to_owned()]), read),
                threads(io::ErrorKind::NotFound.into()),
                threads(io::Error::from_raw_os_error(libc::ESRCH)),
                threads(io::ErrorKind::PermissionDenied.into()),
                listing(Ok(vec!["1".to_owned(), "2".to_owned()]), read),
            ],
            [
                Ok(Some(vec![7, 8])),
                Ok(None),
                Ok(None),
                Err("it can't list its threads: permission denied".to_owned()),
                Err("it can't read thread 2's children: permission denied".to_owned()),
            ]
        );
    }

    #[test]
    fn names_a_zombie_whose_other_threads_run_and_what_it_started() {
        let tree = Tree(vec![
            (100, 1, "S", "capped", 100),
            (400, 100, "Z", "java", 400),
            (401, 400, "S", "sleep", 401),
            (402, 100, "Z", "sh", 402),
            (403, 402, "S", "sleep", 403),
        ]);
        let found = escapees_in(
            100,
            |p| Ok(tree.children(p)),
            |p| {
                Ok(if p == 400 {
                    Some(stat_line(400, "java", "Z", 100, 400, 3))
                } else {
                    tree.stat(p)
                })
            },
            |_, _| false,
            |_, _| false,
        );
        assert_eq!(found, Ok(vec![escapee(400, "java"), escapee(401, "sleep")]));
    }

    #[test]
    fn names_what_an_escapee_handed_the_run_as_it_exited_mid_count() {
        let tree = RefCell::new(Tree(vec![
            (100, 1, "S", "capped", 100),
            (400, 100, "S", "sh", 400),
            (401, 400, "S", "sleep", 401),
        ]));
        let found = escapees_in(
            100,
            |p| Ok(tree.borrow().children(p)),
            |p| {
                if p == 400 && tree.borrow().stat(400).is_some_and(|s| s.contains(" S ")) {
                    tree.borrow_mut().exit(400, 100);
                }
                Ok(tree.borrow().stat(p))
            },
            |_, _| false,
            |_, _| false,
        );
        assert_eq!(found, Ok(vec![escapee(401, "sleep")]));
    }

    #[test]
    fn names_a_child_moved_to_a_thread_whose_list_it_had_read() {
        let tree = Tree(vec![
            (100, 1, "S", "capped", 100),
            (400, 100, "S", "node", 400),
            (401, 400, "S", "sleep", 401),
        ]);
        let reads = RefCell::new(0);
        let found = escapees_in(
            100,
            |p| {
                if p == 400 {
                    *reads.borrow_mut() += 1;
                    if *reads.borrow() == 1 {
                        return Ok(Some(Vec::new()));
                    }
                }
                Ok(tree.children(p))
            },
            |p| Ok(tree.stat(p)),
            |_, _| false,
            |_, _| false,
        );
        assert_eq!(found, Ok(vec![escapee(400, "node"), escapee(401, "sleep")]));
    }

    #[test]
    fn names_the_end_of_a_chain_whose_links_exit_one_walk_at_a_time() {
        // A double fork: each link exits as the walk after the last link's exit reaches it, once
        // the run's own list is read, and reads `Z` there.
        let tree = RefCell::new(Tree(vec![
            (100, 1, "S", "capped", 100),
            (400, 100, "S", "sh", 400),
            (401, 400, "S", "sh", 401),
            (402, 401, "S", "daemon", 402),
        ]));
        let found = escapees_in(
            100,
            |p| Ok(tree.borrow().children(p)),
            |p| {
                let running = tree.borrow().stat(p).is_some_and(|s| s.contains(" S "));
                if running && (p == 400 || p == 401) {
                    tree.borrow_mut().exit(p, 100);
                }
                Ok(tree.borrow().stat(p))
            },
            |_, _| false,
            |_, _| false,
        );
        assert_eq!(found, Ok(vec![escapee(402, "daemon")]));
    }

    #[test]
    fn fails_once_what_it_started_kept_changing_through_every_walk() {
        let walks = RefCell::new(0_u32);
        let found = escapees_in(
            100,
            |p| {
                if p != 100 {
                    return Ok(Some(Vec::new()));
                }
                *walks.borrow_mut() += 1;
                Ok(Some((1..=*walks.borrow()).map(|n| 400 + n).collect()))
            },
            |p| {
                Ok(Some(if p == 401 {
                    stat_line(p, "ma\nke", "S", 100, p, 1)
                } else {
                    stat_line(p, "sleep", "Z", 100, p, 1)
                }))
            },
            |_, _| false,
            |_, _| false,
        );
        assert_eq!(
            found,
            Err(format!(
                "what it started kept changing through {WALK_PASSES} walks of it; its last walk \
                 named ma\\x0ake (pid 401)"
            ))
        );
        assert_eq!(*walks.borrow() as usize, WALK_PASSES);
    }

    #[test]
    fn lists_nothing_below_a_shared_daemon_so_what_it_starts_never_unsettles_the_count() {
        let tree = Tree(vec![
            (100, 1, "S", "capped", 100),
            (500, 100, "S", "gradle", 500),
            (600, 100, "S", "sleep", 600),
        ]);
        let below_shared = RefCell::new(0_u32);
        let found = escapees_in(
            100,
            |p| {
                if p == 500 {
                    *below_shared.borrow_mut() += 1;
                    return Ok(Some(vec![900 + *below_shared.borrow()]));
                }
                Ok(tree.children(p))
            },
            |p| Ok(tree.stat(p)),
            |_, _| false,
            |pid, _| pid == 500,
        );
        assert_eq!(found, Ok(vec![escapee(600, "sleep")]));
        assert_eq!(*below_shared.borrow(), 0);
    }

    #[test]
    fn reads_the_tracer_from_a_status() {
        assert_eq!(
            (
                tracer_pid("Name:\tcapped\nTracerPid:\t0\n"),
                tracer_pid("TracerPid:\t4242\n"),
                tracer_pid("Name:\tcapped\n")
            ),
            (Some(0), Some(4242), None)
        );
    }
}
