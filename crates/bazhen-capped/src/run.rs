//! Runs a command under its caps, in one single-threaded loop: in a capped scope of its own, in a
//! process group of its own that a watchdog samples, or through the capped scope around it.
//!
//! Signals reach the loop as readable fds (`Wakeup`), and its timers are `poll`'s timeout. Nothing
//! here signals a pid read from a listing: a group is signalled through its leader, which stays
//! unreaped (only peeked at, `WNOWAIT`) until the group's last stop is done, and a scope through
//! systemd.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use libc::c_int;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Signal, WaitIdStatus};

use bazhen_cgroup::ChildCgroup;
use bazhen_host_guard::{Leads, SpawnedGroup};
use bazhen_rails::SLICE;
use bazhen_rails::stops::{STOPPED_RUN_GRACE, Stop, Stops};

use crate::args::Cap;
use crate::caps::{CAPPED_ENV, Read, capped_scope, read_file, scope_argv, scope_cgroup};
use crate::cover::OWNS_ENV;
#[cfg(target_os = "linux")]
use crate::cover::gone;
use crate::escape::{Escapee, Listing, Subreaper, gone_from};
#[cfg(target_os = "linux")]
use crate::escape::{children_listed, read_proc};
use crate::helper::output;
use crate::leaves::{LEAVES, in_scope_args};
use crate::probe::unit_name;
use crate::read::{UNNAMED, journal_args, journal_kills, oom_kills, stat_anon, stat_in_group};
#[cfg(target_os = "linux")]
use crate::read::{smaps_shmem, stat_comm, status_anon, status_shmem};
use crate::report::{Ended, Mode, Status, format_duration, printable};
use crate::sys::with_default_signals;

const STOP_GRACE: Duration = Duration::from_secs(10);
const STEP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a run waits, once its command has gone and something is still in it, before it counts
/// that again: a process killed, or ending, as the command exits is gone by then, so it isn't left
/// over. A run whose command left nothing doesn't wait.
pub const LEFTOVER_SETTLE: Duration = Duration::from_millis(500);
/// How often a scope's counters are read: the kernel counts a kill a moment before the scope
/// empties and its cgroup goes.
const SCOPE_SAMPLE: Duration = Duration::from_millis(20);
const GROUP_SAMPLE: Duration =
    Duration::from_millis(if cfg!(target_os = "macos") { 500 } else { 100 });
/// How many of its watchdog's samples a process of another user, whose memory it can't read, may
/// live through before it fails the run: 10 s of macOS's samples, the bound the run's own `ps` had.
/// macOS's `ps` is setuid root, so each one a run starts is such a process, and one a loaded machine
/// slows must not fail the run; one that lives longer, such as `sudo node`, holds memory the cap
/// can't see.
pub(crate) const FOREIGN_SAMPLES: u32 = 20;
// A test binary's, and a run's once a second stop says someone means it. Under nextest's own grace
// of 10 s, so the group's kill lands before nextest kills the runner and leaves the group with no
// one watching it.
const FORWARD_GRACE: Duration = Duration::from_secs(5);
/// The exit code of a command that couldn't be started, as a shell gives one not found.
const NOT_STARTED: i32 = 127;
/// systemd's journal may log a kill a moment after the scope's last process has gone.
const JOURNAL_TRIES: u32 = 5;
const JOURNAL_UNREAD: &str = "journalctl couldn't be read, so a memory kill logged after the scope had gone may have gone uncounted";
const SCOPE_UNREAD: &str = "the enclosing run's memory.events couldn't be read, so a memory kill in it may have gone uncounted";

/// Why a run couldn't be carried through.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(transparent)]
    Signal(#[from] bazhen_host_guard::Error),
    #[error("setting up the run's signal handlers: {0}")]
    Wakeups(#[from] std::io::Error),
    /// The kernel couldn't say whether the command had ended, as once something else has reaped
    /// it: the run can't watch its group or scope any longer.
    #[error("reading whether the command ended: {0}")]
    Ended(std::io::Error),
    /// A test binary's run found its scope with no cgroup for tests, which every scope a run
    /// starts makes first: it would run the test beside the runner, which its kill could take too.
    #[error("the capped scope {scope} has no cgroup for tests to run in: {error}")]
    NoTests {
        scope: String,
        error: std::io::Error,
    },
}

/// The signals a run hears: its command's end, and those it passes on.
struct Heard {
    wakeups: Vec<crate::wakeups::Wakeup>,
}

impl Heard {
    fn new() -> std::io::Result<Self> {
        let signals = [libc::SIGCHLD, libc::SIGTERM, libc::SIGHUP, libc::SIGINT];
        let wakeups = signals
            .into_iter()
            .map(crate::wakeups::Wakeup::new)
            .collect::<Result<_, _>>()?;
        Ok(Self { wakeups })
    }

    /// Waits until a signal arrives or `until`, and returns the signals that arrived.
    fn wait(&self, until: Option<Instant>) -> Vec<c_int> {
        let timeout = until.map(|at| {
            let left = at.saturating_duration_since(Instant::now());
            Timespec::try_from(left).unwrap_or(Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            })
        });
        let fds: Vec<_> = self
            .wakeups
            .iter()
            .map(crate::wakeups::Wakeup::fd)
            .collect();
        let mut polled: Vec<PollFd<'_>> = fds
            .iter()
            .map(|fd| PollFd::new(fd, PollFlags::IN))
            .collect();
        // An interrupted or failed poll is taken as a wake-up with nothing heard: the loop checks
        // its command and timers again.
        let _ = poll(&mut polled, timeout.as_ref());
        self.wakeups
            .iter()
            .filter(|w| w.clear())
            .map(|w| w.signal)
            .collect()
    }
}

fn status_of(status: &WaitIdStatus) -> Status {
    match (status.exit_status(), status.terminating_signal()) {
        (Some(code), _) => Status::Code(code),
        (None, Some(signal)) => Status::Signal(signal),
        (None, None) => Status::Code(1),
    }
}

fn signal_of(raw: c_int) -> Signal {
    Signal::from_named_raw(raw).unwrap_or(Signal::KILL)
}

fn earliest(times: impl IntoIterator<Item = Option<Instant>>) -> Option<Instant> {
    times.into_iter().flatten().min()
}

/// A read of what is still running, which may have found nothing.
trait Found {
    fn none(&self) -> bool;
}

impl<T> Found for Option<Vec<T>> {
    fn none(&self) -> bool {
        self.as_ref().is_some_and(Vec::is_empty)
    }
}

impl<T, E> Found for Result<Vec<T>, E> {
    fn none(&self) -> bool {
        self.as_ref().is_ok_and(Vec::is_empty)
    }
}

/// What `list` finds once the end of the command has settled: a second read, after the settle.
fn settled<R: Found>(list: impl Fn() -> R) -> R {
    let first = list();
    if first.none() {
        return first;
    }
    std::thread::sleep(LEFTOVER_SETTLE);
    list()
}

/// What escaped a run once its command has gone, where its `reaper` counts it, or why it can't
/// see what did: listed after the settle when something has, as what ends with the command is gone
/// by then. Called once the command has been reaped, so the exited children reaped first and last
/// are all adopted ones.
fn escaped_from(
    reaper: Option<&Subreaper>,
    counted: impl Fn(u32, &str) -> bool,
) -> (Option<Vec<Escapee>>, Option<String>) {
    let Some(reaper) = reaper else {
        return (None, None);
    };
    reaper.sweep(&[]);
    let escaped = settled(|| reaper.escaped(&counted));
    reaper.sweep(&[]);
    match escaped {
        Ok(escaped) => (Some(escaped), None),
        Err(why) => (None, Some(why)),
    }
}

/// The names of `pids`' processes, leaving out only one gone before its name could be read: one
/// `listed` no longer lists. One whose name can't be read for any other reason, or whose `/proc`
/// entry is hidden from this user (hidepid) while `listed` still lists it, counts as unnamed.
pub fn names_of(
    pids: &[String],
    listed: impl Fn() -> Vec<String>,
    read: impl Fn(&str) -> std::io::Result<String>,
) -> Vec<String> {
    pids.iter()
        .filter_map(|pid| match read(&format!("/proc/{pid}/comm")) {
            Ok(name) => {
                let name = name.strip_suffix('\n').unwrap_or(&name);
                Some(if name.trim().is_empty() {
                    UNNAMED.to_owned()
                } else {
                    name.to_owned()
                })
            }
            Err(e) => {
                let gone = e.kind() == std::io::ErrorKind::NotFound
                    || e.raw_os_error() == Some(libc::ESRCH);
                (!gone || listed().contains(pid)).then(|| UNNAMED.to_owned())
            }
        })
        .collect()
}

/// The OOM kills the capped scope this process runs in has counted so far, or `None` when its
/// cgroup or that cgroup's `memory.events` can't be read.
fn scope_kills(read: Read<'_>) -> Option<u64> {
    let path = scope_cgroup(read)?;
    read(&format!("/sys/fs/cgroup{path}/memory.events")).map(|text| oom_kills(&text))
}

/// The cgroup a test binary runs in, in the capped scope around this process: `tests/`.
fn tests_cgroup(read: Read<'_>) -> Result<ChildCgroup, RunError> {
    let scope = scope_cgroup(read).unwrap_or_default();
    let dir = format!("/sys/fs/cgroup{scope}/{}", LEAVES.child);
    ChildCgroup::open(Path::new(&dir)).map_err(|error| RunError::NoTests { scope, error })
}

/// The memory kills a run through counts: every OOM kill its enclosing scope counted between
/// `before` and `after`, whichever of the scope's processes it took, or none, and why, when either
/// count is missing. The kernel names no process in its count, so one of a sibling's counts too.
fn kills_through(before: Option<u64>, after: Option<u64>) -> (u32, Option<String>) {
    match (before, after) {
        (Some(before), Some(after)) => (
            u32::try_from(after.saturating_sub(before)).unwrap_or(u32::MAX),
            None,
        ),
        _ => (0, Some(SCOPE_UNREAD.to_owned())),
    }
}

/// What a scope's run reads of its journal: the kills systemd logged, or why it couldn't tell.
fn journaled_kills(unit: &str, since: u64) -> Result<(u32, Option<String>), RunError> {
    for _ in 0..JOURNAL_TRIES {
        let Some(text) = output("journalctl", &journal_args(unit, since), STEP_TIMEOUT)? else {
            return Ok((0, Some(JOURNAL_UNREAD.to_owned())));
        };
        let kills = journal_kills(&text);
        if kills > 0 {
            return Ok((u32::try_from(kills).unwrap_or(u32::MAX), None));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok((0, None))
}

fn systemctl(args: &[&str], limit: Duration) -> Result<Option<String>, RunError> {
    let args: Vec<String> = ["--user"]
        .iter()
        .chain(args)
        .map(|a| (*a).to_owned())
        .collect();
    Ok(output("systemctl", &args, limit)?)
}

/// Watches a scope's `systemd-run` until it ends, passing SIGTERM and SIGHUP on to the scope and
/// SIGKILL after a grace, and sampling its counters as it goes. A copy of a stop passed on, within
/// `REPEATED_STOP`, isn't passed on again: the scope's processes have it already. The grace is
/// `STOPPED_RUN_GRACE` after a run's first stop, for it to clean up, and `STOP_GRACE` after a test
/// binary's or a later stop.
fn watch_scope(
    child: &mut std::process::Child,
    heard: &Heard,
    unit: &str,
    as_run: bool,
    sample: &mut impl FnMut(),
    reaper: Option<&Subreaper>,
) -> Result<Status, RunError> {
    let mut escalation: Option<Instant> = None;
    let mut stops = Stops::default();
    let graces = Graces::new(as_run, STOP_GRACE);
    let started = Instant::now();
    let command = child.id();
    loop {
        sample();
        // A command something else reaped never reads as ended: the watch ends, rather than wait
        // on through the scope's own time cap and every signal for an exit it can't see.
        if let Some(exit) = child.try_wait().map_err(RunError::Ended)? {
            break Ok(exit.code().map_or_else(
                || {
                    Status::Signal(
                        std::os::unix::process::ExitStatusExt::signal(&exit)
                            .unwrap_or(libc::SIGKILL),
                    )
                },
                Status::Code,
            ));
        }
        if escalation.is_some_and(|at| Instant::now() >= at) {
            escalation = Some(Instant::now() + Duration::from_secs(u64::from(u32::MAX)));
            systemctl(&["kill", "--signal=SIGKILL", unit], STEP_TIMEOUT)?;
        }
        let next = earliest([Some(Instant::now() + SCOPE_SAMPLE), escalation]);
        for signal in heard.wait(next) {
            if signal == libc::SIGCHLD
                && let Some(reaper) = reaper
            {
                reaper.sweep(&[command]);
            }
            if signal == libc::SIGTERM || signal == libc::SIGHUP {
                let Some(due) = on_stop(
                    &mut stops,
                    escalation,
                    started.elapsed(),
                    Instant::now(),
                    graces,
                ) else {
                    continue;
                };
                let name = if signal == libc::SIGTERM {
                    "SIGTERM"
                } else {
                    "SIGHUP"
                };
                systemctl(&["kill", &format!("--signal={name}"), unit], STEP_TIMEOUT)?;
                escalation = Some(due);
            }
        }
    }
}

/// Runs a command in a capped scope. Signals reach the whole scope through systemd, which also
/// reaches processes in other groups (nextest gives each test its own), and a scope that outlives
/// a stop request by its grace (`watch_scope`) is killed. Once the command has gone, so does its
/// scope: whatever it left behind, counted first, would otherwise run on to the time cap, holding
/// cargo's lock. The child stays in this process's group, so a signal to the group, from nextest
/// or a terminal, reaches it too; SIGINT is therefore only waited out, since a second one makes
/// vitest and pnpm abandon their cleanup.
///
/// A kill the command outlived goes uncounted when the command exits before the counter is read
/// again, taking the scope with it. `as_run`, for a run rather than a test binary, reads the
/// journal after any run that saw none and counts what the command left; without it, the journal
/// is read only after a command that died by SIGKILL, and nothing is counted.
///
/// # Errors
///
/// When the run's signals can't be heard, or the chokepoint refuses to stop a hung helper.
pub fn run_in_scope(
    command: &str,
    args: &[String],
    cap: Cap,
    as_run: bool,
    mark: &[(&str, OsString)],
    reaper: Option<&Subreaper>,
) -> Result<Ended, RunError> {
    let heard = Heard::new()?;
    let unit = unit_name();
    let uid = rustix::process::getuid().as_raw();
    let dir = format!(
        "/sys/fs/cgroup/user.slice/user-{uid}.slice/user@{uid}.service/bazhen.slice/{SLICE}/{unit}"
    );
    let started = Instant::now();
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (mut peak, mut kills) = (0u64, 0u64);
    let mut sample = || {
        peak = peak.max(stat_anon(
            &read_file(&format!("{dir}/memory.stat")).unwrap_or_default(),
        ));
        kills = kills.max(oom_kills(
            &read_file(&format!("{dir}/memory.events")).unwrap_or_default(),
        ));
    };
    // The scope runs this very binary, at its path in /proc, which a rebuild mid-run can't change.
    let exe = format!("/proc/{}/exe", std::process::id());
    let in_scope = in_scope_args(cap.memory, command, args);
    let mut systemd_run = Command::new("systemd-run");
    systemd_run
        .args(scope_argv(&unit, cap, &exe, &in_scope))
        .env(CAPPED_ENV, format!("systemd:{unit}"));
    let spawned = handed(&mut systemd_run, mark).spawn();
    let status = match spawned {
        Err(_) => Status::Code(NOT_STARTED),
        Ok(mut child) => {
            let watched = watch_scope(&mut child, &heard, &unit, as_run, &mut sample, reaper);
            if watched.is_err() {
                // A refused kill left the scope running: stop it, and reap systemd-run, which
                // ends with it, before the error goes up. A stop that failed leaves the command
                // running, which `--scope` made of systemd-run itself: it is killed at the limit.
                let _ = systemctl(&["stop", &unit], STOP_GRACE + STEP_TIMEOUT);
                let _ = crate::helper::reap_within(&mut child, STEP_TIMEOUT);
            }
            watched?
        }
    };
    // Before the settle and the stop, which may wait out a leftover ignoring SIGTERM.
    let timed_out = started.elapsed() >= cap.time;
    sample();
    // A zombie isn't listed, and the scope may already have gone with its last process. Its
    // processes are in its two cgroups, or in the scope itself if they were never made.
    let procs = || -> Vec<String> {
        [
            String::new(),
            format!("/{}", LEAVES.own),
            format!("/{}", LEAVES.child),
        ]
        .into_iter()
        .filter_map(|leaf| read_file(&format!("{dir}{leaf}/cgroup.procs")))
        .flat_map(|text| {
            text.lines()
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
    };
    let left = as_run
        .then(|| {
            settled(|| {
                Some(names_of(&procs(), procs, |p: &str| {
                    std::fs::read_to_string(p)
                }))
            })
        })
        .flatten();
    // `stop` sends what is left SIGTERM, and SIGKILL after the scope's TimeoutStopSec of 10 s, and
    // returns once it has gone.
    systemctl(&["stop", &unit], STOP_GRACE + STEP_TIMEOUT)?;
    // Once the scope has stopped, nothing is in it: what is still alive left it.
    let in_scope = |pid: u32, _: &str| {
        read_file(&format!("/proc/{pid}/cgroup"))
            .and_then(|text| bazhen_cgroup::cgroup_of(text.as_bytes()).map(str::to_owned))
            .is_some_and(|path| LEAVES.scope_of(&path).ends_with(&format!("/{unit}")))
    };
    let (escaped, unseen) = escaped_from(reaper, in_scope);
    let (memory_kills, uncounted) =
        if kills == 0 && (as_run || status == Status::Signal(libc::SIGKILL)) {
            journaled_kills(&unit, since)?
        } else {
            (u32::try_from(kills).unwrap_or(u32::MAX), None)
        };
    Ok(Ended {
        status,
        peak,
        memory_kills,
        timed_out,
        leftover: left.as_ref().map_or(0, Vec::len),
        left,
        uncounted,
        escaped,
        stopping: None,
        unseen,
        unweighed: None,
        foreign: Vec::new(),
    })
}

/// What a group's own watchdog samples: its whole tree, or nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Watch {
    Tree,
    None,
}

/// The memory of process `pid`: its own anonymous memory, and its proportional share of what it
/// shares, from its `/proc` files as `read` reads each. `None` when its `status` reads it gone.
///
/// Its share is read from `smaps_rollup`, which the kernel lets only a process that may ptrace it
/// read. For one it may not, such as another user's or one that isn't dumpable, it counts all the
/// shared memory its `status` maps, which is at least its share, so the cap fires no later. An
/// `smaps_rollup` that reads gone is a process exiting, whose memory the kernel released before
/// its `/proc` entry goes (`show_smaps_rollup`, `fs/proc/task_mmu.c`): it holds its own memory, as
/// its `status` read it, and no share.
///
/// # Errors
///
/// Why a file it needs can't be read.
#[cfg(target_os = "linux")]
fn memory_of(
    pid: u32,
    read: impl Fn(&str) -> std::io::Result<String>,
) -> Result<Option<u64>, String> {
    let unread = |file: &str, e: std::io::Error| format!("it can't read /proc/{pid}/{file}: {e}");
    let status = match read("status") {
        Ok(status) => status,
        Err(e) if gone(&e) => return Ok(None),
        Err(e) => return Err(unread("status", e)),
    };
    let mapped = status_shmem(&status);
    // smaps_rollup walks the process's page tables, so it is read only where there is shmem.
    let shared = if mapped == 0 {
        0
    } else {
        match read("smaps_rollup") {
            Ok(rollup) => smaps_shmem(&rollup),
            Err(e) if gone(&e) => 0,
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => mapped,
            Err(e) => return Err(unread("smaps_rollup", e)),
        }
    };
    Ok(Some(status_anon(&status).saturating_add(shared)))
}

/// What one sample of a tree's memory read: its bytes, and why it couldn't read them all, when it
/// couldn't. The bytes are then fewer than the tree holds.
#[derive(Debug, PartialEq, Eq)]
struct Sample {
    bytes: u64,
    unread: Option<String>,
    /// The processes that run as another user it left out of the bytes, by pid and name: macOS
    /// reads only this user's memory.
    foreign: Vec<(u32, String)>,
}

/// What a run's watchdog has read of its memory: its peak, and why it couldn't read all of it,
/// from the first sample that couldn't.
#[derive(Debug, Default)]
struct Weighed {
    peak: u64,
    unread: Option<String>,
    /// Each process of another user a sample left out, by pid, with its name and how many samples
    /// left it out.
    foreign: BTreeMap<u32, (String, u32)>,
}

impl Weighed {
    /// Takes in `sample`, and returns its bytes.
    fn took(&mut self, sample: Sample) -> u64 {
        self.peak = self.peak.max(sample.bytes);
        self.unread = self.unread.take().or(sample.unread);
        for (pid, name) in sample.foreign {
            let (named, samples) = self.foreign.entry(pid).or_insert((name, 0));
            *samples += 1;
            if *samples == FOREIGN_SAMPLES {
                self.unread.get_or_insert_with(|| {
                    format!(
                        "process {pid} ({}), which runs as another user, was in the run for {} \
                         and it can't read its memory",
                        printable(named),
                        format_duration(GROUP_SAMPLE * FOREIGN_SAMPLES)
                    )
                });
            }
        }
        sample.bytes
    }
}

/// The memory of `root`, a child of `own`, and its descendants, from each process's `children`
/// list and its memory as `memory` reads it: no scan of all of `/proc`. A process gone, as
/// `gone_from` tells, holds none. What can't be read is left out of the bytes and said in
/// `unread`, and the walk goes on.
fn tree_memory(
    own: u32,
    root: u32,
    children: impl Fn(u32) -> Listing,
    memory: impl Fn(u32) -> Result<Option<u64>, String>,
) -> Sample {
    let mut sample = Sample {
        bytes: 0,
        unread: None,
        foreign: Vec::new(),
    };
    let mut seen = Vec::new();
    let mut stack = vec![(root, own)];
    while let Some((pid, parent)) = stack.pop() {
        if seen.contains(&pid) {
            continue;
        }
        seen.push(pid);
        let read = memory(pid).and_then(|bytes| match bytes {
            None => gone_from(pid, parent, &children).map(|()| None),
            bytes => Ok(bytes),
        });
        match read {
            Ok(Some(bytes)) => sample.bytes = sample.bytes.saturating_add(bytes),
            Ok(None) => continue,
            Err(why) => {
                sample.unread.get_or_insert(why);
            }
        }
        match children(pid) {
            Ok(listed) => stack.extend(listed.unwrap_or_default().into_iter().map(|c| (c, pid))),
            Err(why) => {
                sample.unread.get_or_insert_with(|| {
                    format!("it can't list process {pid}'s children: {why}")
                });
            }
        }
    }
    sample
}

/// What a send to the group means for the run. A group the kernel won't signal has gone, or holds
/// only what this user can't signal: the run goes on watching. A target the floor refuses is a
/// fault, and surfaces.
fn sent(sending: Result<bool, bazhen_host_guard::Error>) -> Result<(), RunError> {
    match sending {
        Err(refused @ bazhen_host_guard::Error::Unsafe { .. }) => Err(refused.into()),
        Ok(_) | Err(bazhen_host_guard::Error::Os { .. }) => Ok(()),
    }
}

/// The memory of `root` and its tree, read in this process from libproc, so no `ps` a loaded
/// machine can hold past its limit leaves a sample unread.
#[cfg(target_os = "macos")]
fn sample_tree(root: u32) -> Sample {
    weigh_tree(
        root,
        rustix::process::geteuid().as_raw(),
        crate::macos::children,
        crate::macos::resident,
        crate::macos::owner,
        crate::macos::name,
    )
}

/// The memory of `root` and its tree, from each process's `children` and its `resident` memory. A
/// process whose `owner` isn't `euid`, this process's user, is left out of the bytes and named, by
/// `name`, in `foreign`; its children are walked, and weighed when they run as this user.
#[cfg(target_os = "macos")]
fn weigh_tree(
    root: u32,
    euid: u32,
    children: impl Fn(u32) -> std::io::Result<Vec<u32>>,
    resident: impl Fn(u32) -> std::io::Result<u64>,
    owner: impl Fn(u32) -> std::io::Result<u32>,
    name: impl Fn(u32) -> std::io::Result<String>,
) -> Sample {
    let foreign = std::cell::RefCell::new(Vec::new());
    let weigh = |pid: u32| {
        held_by(pid, resident(pid), || owner(pid), euid).map(|held| match held {
            Held::Bytes(bytes) => Some(bytes),
            Held::Foreign => {
                let named = name(pid).unwrap_or_else(|_| format!("pid {pid}"));
                foreign.borrow_mut().push((pid, named));
                Some(0)
            }
        })
    };
    let mut sample = tree_memory(
        std::process::id(),
        root,
        |pid| children(pid).map(Some).map_err(|e| e.to_string()),
        weigh,
    );
    sample.foreign = foreign.into_inner();
    sample
}

/// The memory of `root` and its tree, from `/proc`.
#[cfg(target_os = "linux")]
fn sample_tree(root: u32) -> Sample {
    tree_memory(std::process::id(), root, children_listed, |pid| {
        memory_of(pid, |file| read_proc(pid, file))
    })
}

/// What libproc read of a process's memory.
#[cfg(target_os = "macos")]
#[derive(Debug, PartialEq, Eq)]
enum Held {
    Bytes(u64),
    /// One that runs as another user, such as a setuid `ps`: libproc reads only this user's memory.
    Foreign,
}

/// What process `pid` holds, from `read`, its resident memory as libproc gave it. One that reads
/// gone (`ESRCH`) is a zombie its parent still lists, or a process that has just ended, and holds
/// none: macOS hides no live process from its user, so it never needs `gone_from`'s check.
///
/// A read refused (`EPERM`) is another user's process only when `owner` says it runs as a user
/// that isn't `euid`, this process's: a sandbox's policy refuses this user's own as well. One whose
/// owner reads gone ended between the two reads, and holds none.
///
/// # Errors
///
/// Why its memory couldn't be read, for any reason but that it runs as another user.
#[cfg(target_os = "macos")]
fn held_by(
    pid: u32,
    read: std::io::Result<u64>,
    owner: impl FnOnce() -> std::io::Result<u32>,
    euid: u32,
) -> Result<Held, String> {
    match read {
        Ok(bytes) => Ok(Held::Bytes(bytes)),
        Err(e) if e.raw_os_error() == Some(libc::ESRCH) => Ok(Held::Bytes(0)),
        Err(e) if e.raw_os_error() == Some(libc::EPERM) => match owner() {
            Ok(uid) if uid != euid => Ok(Held::Foreign),
            Ok(_) => Err(format!(
                "it can't read the memory of process {pid}, though it runs as its own user: {e}"
            )),
            Err(whose) if whose.raw_os_error() == Some(libc::ESRCH) => Ok(Held::Bytes(0)),
            Err(whose) => Err(format!(
                "it can't read the memory of process {pid}, nor whose it is: {e}; {whose}"
            )),
        },
        Err(e) => Err(format!("it can't read the memory of process {pid}: {e}")),
    }
}

/// The names of the live processes in group `pgid`, from libproc: no signal. None when the group
/// can't be listed.
#[cfg(target_os = "macos")]
fn group_members(pgid: u32) -> Option<Vec<String>> {
    let listed = crate::macos::group(pgid).ok()?;
    Some(live_names(&listed, crate::macos::name))
}

/// The names of the live processes in group `pgid`: a read of `/proc`, no signal. Each name comes
/// from the same read that put its process in the group. None when `/proc` can't be listed.
#[cfg(target_os = "linux")]
fn group_members(pgid: u32) -> Option<Vec<String>> {
    let entries = std::fs::read_dir("/proc").ok()?;
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(id) = file
            .to_str()
            .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        let stat = read_file(&format!("/proc/{id}/stat")).unwrap_or_default();
        if stat_in_group(&stat, pgid) {
            names.push(stat_comm(&stat));
        }
    }
    Some(names)
}

/// The names of `pids`' processes, as `name` reads each, leaving out one that reads gone
/// (`ESRCH`): a zombie, which macOS still lists in its group, or one that has ended. One whose name
/// can't be read for any other reason, or reads empty, counts as unnamed.
#[cfg(target_os = "macos")]
fn live_names(pids: &[u32], name: impl Fn(u32) -> std::io::Result<String>) -> Vec<String> {
    pids.iter()
        .filter_map(|&pid| match name(pid) {
            Ok(name) if name.trim().is_empty() => Some(UNNAMED.to_owned()),
            Ok(name) => Some(name),
            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => None,
            Err(_) => Some(UNNAMED.to_owned()),
        })
        .collect()
}

/// The end of a command that couldn't be started.
fn not_started() -> Ended {
    Ended {
        status: Status::Code(NOT_STARTED),
        peak: 0,
        memory_kills: 0,
        timed_out: false,
        leftover: 0,
        left: None,
        uncounted: None,
        escaped: None,
        stopping: None,
        unseen: None,
        unweighed: None,
        foreign: Vec::new(),
    }
}

/// How long a command has after a stop passed on to it before it is killed.
#[derive(Debug, Clone, Copy)]
struct Graces {
    /// After the first stop.
    first: Duration,
    /// After a later one.
    again: Duration,
}

impl Graces {
    /// `STOPPED_RUN_GRACE` after a run's first stop, for it to clean up, and `short` after a test
    /// binary's or a later stop.
    const fn new(as_run: bool, short: Duration) -> Self {
        Self {
            first: if as_run { STOPPED_RUN_GRACE } else { short },
            again: short,
        }
    }
}

/// What a stop heard `at` into the run, `now`, does: `None` for a copy of one passed on, which
/// isn't passed on again; otherwise when the kill comes once it is passed on, its grace from now,
/// or sooner if a kill was due sooner already.
fn on_stop(
    stops: &mut Stops,
    due: Option<Instant>,
    at: Duration,
    now: Instant,
    graces: Graces,
) -> Option<Instant> {
    let grace = match stops.heard(at) {
        Stop::Repeat => return None,
        Stop::First => graces.first,
        Stop::Again => graces.again,
    };
    let kill = now + grace;
    Some(due.map_or(kill, |due| due.min(kill)))
}

/// Runs `bin` in a session, and so a group, of its own, out of reach of a terminal's job control,
/// and, but for `Watch::None`, watches its memory. Past
/// the memory cap the group gets SIGKILL at once (at gigabytes a second, a grace period is
/// gigabytes more); past the time cap, or on a SIGTERM, SIGHUP or SIGINT passed on to it, SIGTERM
/// (or that signal), then SIGKILL if it hasn't gone. A copy of a stop passed on, within
/// `REPEATED_STOP`, isn't passed on again, so the command hears each stop once. The kill comes
/// `STOPPED_RUN_GRACE` after the first stop to `as_run`, a run rather than a test binary, for it to
/// clean up, and `FORWARD_GRACE` after a test binary's or a later stop. Once the command has gone,
/// whatever it left in its group is killed, and with `as_run` counted first.
///
/// # Errors
///
/// When the run's signals can't be heard, or the chokepoint refuses a send to the group.
pub fn run_group(
    bin: &str,
    argv: &[String],
    cap: Cap,
    watching: Watch,
    as_run: bool,
    around: Around<'_>,
) -> Result<Ended, RunError> {
    let Around { mark, reaper, into } = around;
    let heard = Heard::new()?;
    let kills_before = (watching == Watch::None).then(|| scope_kills(&read_file));
    let mut command = Command::new(bin);
    handed(command.args(argv), mark);
    into.join_on_spawn(&mut command);
    with_default_signals(&mut command);
    if watching != Watch::None {
        command.env(CAPPED_ENV, format!("fallback:{}", std::process::id()));
    }
    let Ok(spawned) = SpawnedGroup::spawn(&mut command, Leads::Session) else {
        return Ok(not_started());
    };
    let raw = spawned.leader().as_raw_pid().unsigned_abs();
    let stop = |signal: c_int| sent(spawned.signal(signal_of(signal)));
    let started = Instant::now();
    let deadline = started + cap.time;
    let (mut kills, mut timed_out) = (0u32, false);
    let mut weighed = Weighed::default();
    let mut escalation: Option<Instant> = None;
    let mut escalated = false;
    let mut stops = Stops::default();
    let graces = Graces::new(as_run, FORWARD_GRACE);
    // The first sample comes one interval in, as the TS watchdog's first tick did.
    let mut next_sample = (watching != Watch::None).then_some(started + GROUP_SAMPLE);
    let status = loop {
        // Peeked at, so the leader stays unreaped and its group's number its own.
        if let Some(status) = spawned.ended().map_err(RunError::Ended)? {
            break status_of(&status);
        }
        let now = Instant::now();
        if let Some(at) = next_sample.filter(|&at| now >= at) {
            let bytes = weighed.took(sample_tree(raw));
            if bytes > cap.memory && kills == 0 {
                kills = 1;
                stop(libc::SIGKILL)?;
            }
            next_sample = Some(at.max(now) + GROUP_SAMPLE);
        }
        if !timed_out && now >= deadline {
            timed_out = true;
            stop(libc::SIGTERM)?;
            escalation.get_or_insert(now + STOP_GRACE);
        }
        if !escalated && escalation.is_some_and(|at| now >= at) {
            escalated = true;
            stop(libc::SIGKILL)?;
        }
        let pending = escalation.filter(|_| !escalated);
        let until = earliest([next_sample, (!timed_out).then_some(deadline), pending]);
        for signal in heard.wait(until) {
            if signal == libc::SIGCHLD
                && let Some(reaper) = reaper
            {
                reaper.sweep(&[raw]);
            }
            if signal != libc::SIGCHLD
                && let Some(due) = on_stop(
                    &mut stops,
                    escalation,
                    started.elapsed(),
                    Instant::now(),
                    graces,
                )
            {
                stop(signal)?;
                escalation = Some(due);
            }
        }
    };
    let left = if as_run {
        settled(|| group_members(raw))
    } else {
        None
    };
    // The leader is unreaped still, so its group's number can't be another's yet.
    if left.as_ref().is_none_or(|l| !l.is_empty()) {
        stop(libc::SIGKILL)?;
    }
    // Its end was peeked at already; this reaps it.
    let _ = spawned.reap();
    let (escaped, unseen) = escaped_from(reaper, |_, stat: &str| stat_in_group(stat, raw));
    let mut uncounted = None;
    if let Some(before) = kills_before {
        (kills, uncounted) = kills_through(before, scope_kills(&read_file));
    }
    Ok(Ended {
        status,
        peak: weighed.peak,
        memory_kills: kills,
        timed_out,
        leftover: left.as_ref().map_or(0, Vec::len),
        left,
        uncounted,
        escaped,
        stopping: None,
        unseen,
        unweighed: weighed.unread,
        foreign: weighed
            .foreign
            .into_values()
            .map(|(name, _)| name)
            .collect(),
    })
}

/// `command` with the run's mark, and without `OWNS_ENV`: only the outermost capped may claim its
/// PID namespace.
fn handed<'c>(command: &'c mut Command, mark: &[(&str, OsString)]) -> &'c mut Command {
    command
        .envs(mark.iter().map(|(name, value)| (name, value)))
        .env_remove(OWNS_ENV)
}

/// What a run starts its command with: the mark that names the run to a runner below it, the
/// subreaper its orphans come to, where it is one, and the cgroup it goes into as it starts.
#[derive(Debug, Clone, Copy)]
pub struct Around<'a> {
    pub mark: &'a [(&'a str, OsString)],
    pub reaper: Option<&'a Subreaper>,
    pub into: &'a ChildCgroup,
}

static STAYS: ChildCgroup = ChildCgroup::none();

impl<'a> Around<'a> {
    /// A command that stays in its run's cgroup.
    #[must_use]
    pub fn new(mark: &'a [(&'a str, OsString)], reaper: Option<&'a Subreaper>) -> Self {
        Self {
            mark,
            reaper,
            into: &STAYS,
        }
    }
}

/// Runs `command` as `mode` says. `as_run` is for a run rather than a test binary: it counts what
/// the command left, and under systemd every kill the command outlived.
///
/// # Errors
///
/// `run_in_scope`'s or `run_group`'s.
pub fn run_in(
    mode: Mode,
    command: &str,
    args: &[String],
    cap: Cap,
    as_run: bool,
    owned: impl FnOnce() -> (String, Vec<String>),
    around: Around<'_>,
) -> Result<Ended, RunError> {
    match mode {
        Mode::Scope => run_in_scope(command, args, cap, as_run, around.mark, around.reaper),
        Mode::Watched => run_group(command, args, cap, Watch::Tree, true, around),
        Mode::Owned => {
            let (bin, line) = owned();
            run_group(&bin, &line, cap, Watch::Tree, false, around)
        }
        // A test binary goes into its scope's tests' cgroup, so a kill at the tests' cap never
        // takes the runner.
        Mode::Through if !as_run => {
            let tests = tests_cgroup(&read_file)?;
            let around = Around {
                into: &tests,
                ..around
            };
            run_group(command, args, cap, Watch::None, false, around)
        }
        Mode::Through => run_group(command, args, cap, Watch::None, true, around),
    }
}

/// The memory cap of the capped scope around this process, for a run through.
#[must_use]
pub fn enclosing_cap() -> Option<u64> {
    capped_scope(&read_file)
}

#[cfg(test)]
mod tests {
    use std::io;

    use bazhen_rails::stops::REPEATED_STOP;

    use super::*;

    const SCOPE: &str = "/bazhen.slice/bazhen-tests.slice/bazhen-capped-42-1.scope";

    #[test]
    fn passes_a_stop_on_once_and_kills_a_run_its_grace_after_the_first_and_soon_after_a_second() {
        let now = Instant::now();
        let secs = Duration::from_secs;
        let heard = |graces: Graces, stops: &[(Duration, Option<Instant>)]| {
            let mut counted = Stops::default();
            stops
                .iter()
                .map(|&(at, due)| on_stop(&mut counted, due, at, now, graces))
                .collect::<Vec<_>>()
        };
        let (run, first) = (secs(1), Some(now + STOPPED_RUN_GRACE));
        let copy = run + REPEATED_STOP.saturating_sub(Duration::from_millis(1));
        let second = run + REPEATED_STOP + secs(1);
        for short in [FORWARD_GRACE, STOP_GRACE] {
            assert_eq!(
                (
                    heard(
                        Graces::new(true, short),
                        &[(run, None), (copy, first), (second, first)]
                    ),
                    heard(Graces::new(false, short), &[(run, None)]),
                    heard(Graces::new(true, short), &[(run, Some(now + secs(1)))]),
                ),
                (
                    vec![first, None, Some(now + short)],
                    vec![Some(now + short)],
                    vec![Some(now + secs(1))],
                ),
                "{short:?}"
            );
        }
    }

    #[test]
    fn reads_the_oom_kills_of_the_scope_it_runs_in_from_either_of_its_cgroups() {
        let events = format!("/sys/fs/cgroup{SCOPE}/memory.events");
        let kills = |cgroup: Option<String>, events: Option<&str>| {
            let cgroup = cgroup.map(|path| format!("0::{path}\n"));
            scope_kills(&|path| match path {
                "/proc/self/cgroup" => cgroup.clone(),
                _ if Some(path) == events => Some("low 0\nmax 9\noom 3\noom_kill 2\n".to_owned()),
                _ => None,
            })
        };
        for leaf in ["", "/runner", "/tests"] {
            assert_eq!(
                kills(Some(format!("{SCOPE}{leaf}")), Some(&events)),
                Some(2),
                "{leaf}"
            );
        }
        assert_eq!(kills(Some(SCOPE.to_owned()), None), None);
        assert_eq!(kills(None, Some(&events)), None);
        assert_eq!(kills(Some(format!("{SCOPE}/other")), Some(&events)), None);
    }

    #[test]
    fn puts_a_test_binary_in_its_scopes_tests_cgroup_or_names_the_scope_that_has_none() {
        let cgroup = format!("0::{SCOPE}/runner\n");
        let read = |path: &str| (path == "/proc/self/cgroup").then(|| cgroup.clone());
        // No such cgroup on this machine: the refusal names the scope.
        match tests_cgroup(&read) {
            Err(RunError::NoTests { scope, .. }) => assert_eq!(scope, SCOPE),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn counts_every_oom_kill_its_enclosing_scope_counted_while_a_run_through_ran() {
        assert_eq!(kills_through(Some(3), Some(3)), (0, None));
        assert_eq!(kills_through(Some(3), Some(4)), (1, None));
        assert_eq!(kills_through(Some(0), Some(2)), (2, None));
        assert_eq!(kills_through(Some(5), Some(2)), (0, None));
    }

    #[test]
    fn says_a_kill_may_have_gone_uncounted_when_either_count_is_missing() {
        let unread = (0, Some(SCOPE_UNREAD.to_owned()));
        assert_eq!(kills_through(None, Some(4)), unread);
        assert_eq!(kills_through(Some(4), None), unread);
        assert_eq!(kills_through(None, None), unread);
    }

    #[test]
    fn hands_a_command_the_runs_mark_and_never_the_claim_to_its_namespace() {
        let mut command = Command::new("true");
        command.env(OWNS_ENV, "1");
        let mark = [("BZ_CAPPED_RUN", OsString::from("7:9:1:2"))];
        let handed: Vec<_> = handed(&mut command, &mark)
            .get_envs()
            .map(|(name, value)| (name.to_owned(), value.map(ToOwned::to_owned)))
            .collect();
        assert_eq!(
            handed,
            [
                ("BZ_CAPPED_OWNS_PID_NAMESPACE".into(), None),
                ("BZ_CAPPED_RUN".into(), Some("7:9:1:2".into())),
            ]
        );
    }

    /// A scope's command that something else reaped can't be seen to end: the watch says so at
    /// once, rather than wait on past the scope's time cap and every signal. Bounded by a channel's
    /// wait, so a watch that never ends fails the test rather than hang it, and nothing is sent.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn ends_a_scope_watch_whose_command_something_else_reaped() {
        bazhen_test_signal::require_sandbox().unwrap();
        let mut child = Command::new("true").spawn().unwrap();
        let pid = rustix::process::Pid::from_child(&child);
        let reaped = rustix::process::waitid(
            rustix::process::WaitId::Pid(pid),
            rustix::process::WaitIdOptions::EXITED,
        );
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let heard = Heard::new().unwrap();
            let watched = watch_scope(&mut child, &heard, "bz-none.scope", true, &mut || {}, None);
            let _ = tx.send(matches!(watched, Err(RunError::Ended(_))));
        });
        assert_eq!(
            (reaped.is_ok(), rx.recv_timeout(Duration::from_secs(10))),
            (true, Ok(true))
        );
    }

    #[test]
    fn goes_on_watching_a_group_the_kernel_wont_signal_but_surfaces_a_refused_target() {
        let leader = rustix::process::Pid::from_raw(4242).unwrap();
        let os = bazhen_host_guard::Error::Os {
            target: bazhen_host_guard::Target::Group(leader),
            source: rustix::io::Errno::PERM,
        };
        let floor = bazhen_host_guard::Error::Unsafe {
            target: bazhen_host_guard::Target::Group(leader),
            why: bazhen_host_guard::Unsafe::This,
        };
        assert_eq!(
            [sent(Ok(true)), sent(Err(os)), sent(Err(floor))].map(|s| s.is_ok()),
            [true, true, false]
        );
    }

    /// Reads each `/proc` file `files` names its answer for, an `errno` where it names one, and
    /// finds no other: `ENOENT`, as one gone.
    #[cfg(target_os = "linux")]
    fn proc_files(
        files: &[(&'static str, Result<&'static str, rustix::io::Errno>)],
    ) -> impl Fn(&str) -> std::io::Result<String> {
        move |file| match files.iter().find(|(f, _)| *f == file) {
            Some((_, Ok(text))) => Ok((*text).to_owned()),
            Some((_, Err(errno))) => Err((*errno).into()),
            None => Err(rustix::io::Errno::NOENT.into()),
        }
    }

    #[cfg(target_os = "linux")]
    const PLAIN: &str = "RssAnon:\t 2 kB\nRssShmem:\t 0 kB\n";
    #[cfg(target_os = "linux")]
    const SHARES: &str = "RssAnon:\t 2 kB\nRssShmem:\t 8 kB\n";

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_a_processs_memory_as_gone_or_unread_but_never_as_none_held() {
        let rollup = "Pss_Shmem:\t 4 kB\n";
        let emfile = rustix::io::Errno::MFILE;
        assert_eq!(
            [
                memory_of(7, proc_files(&[("status", Ok(PLAIN))])),
                memory_of(
                    7,
                    proc_files(&[("status", Ok(SHARES)), ("smaps_rollup", Ok(rollup))])
                ),
                memory_of(7, proc_files(&[])),
                memory_of(7, proc_files(&[("status", Err(emfile))])),
                memory_of(
                    7,
                    proc_files(&[("status", Ok(SHARES)), ("smaps_rollup", Err(emfile))])
                ),
            ],
            [
                Ok(Some(2048)),
                Ok(Some(6144)),
                Ok(None),
                Err(format!(
                    "it can't read /proc/7/status: {}",
                    std::io::Error::from(emfile)
                )),
                Err(format!(
                    "it can't read /proc/7/smaps_rollup: {}",
                    std::io::Error::from(emfile)
                )),
            ]
        );
    }

    /// One whose share it may not read counts all the shared memory it maps; one whose memory is
    /// released as it exits, between its two reads, holds what its `status` read, as it was then.
    #[cfg(target_os = "linux")]
    #[test]
    fn counts_all_a_processs_shared_memory_where_it_cant_read_its_share_and_none_once_released() {
        use rustix::io::Errno;
        let counts = |rollup: Errno| {
            memory_of(
                7,
                proc_files(&[("status", Ok(SHARES)), ("smaps_rollup", Err(rollup))]),
            )
        };
        assert_eq!(
            [
                counts(Errno::ACCESS),
                counts(Errno::PERM),
                counts(Errno::SRCH),
                counts(Errno::NOENT),
            ],
            [
                Ok(Some(10 * 1024)),
                Ok(Some(10 * 1024)),
                Ok(Some(2048)),
                Ok(Some(2048))
            ]
        );
    }

    /// A tree of `(pid, parent)`: 1, the run, and the command 10 under it, each holding its pid in
    /// bytes.
    const TREE: [(u32, u32); 5] = [(1, 0), (10, 1), (11, 10), (12, 11), (13, 10)];

    /// `pid`'s children in `TREE`, `None` when it isn't in it, as one gone.
    fn kids(pid: u32) -> Option<Vec<u32>> {
        TREE.iter().any(|row| row.0 == pid).then(|| {
            TREE.iter()
                .filter(|row| row.1 == pid)
                .map(|row| row.0)
                .collect()
        })
    }

    #[test]
    fn sums_a_trees_memory_and_says_why_when_it_couldnt_read_a_process_or_a_list() {
        let held = |pid: u32| Ok(Some(u64::from(pid)));
        let unread = |bad: u32| {
            move |pid: u32| {
                if pid == bad {
                    Err("emfile".to_owned())
                } else {
                    held(pid)
                }
            }
        };
        assert_eq!(
            [
                tree_memory(1, 10, |p| Ok(kids(p)), held),
                tree_memory(1, 10, |p| Ok(kids(p)), unread(11)),
                tree_memory(
                    1,
                    10,
                    |p| if p == 11 {
                        Err("denied".to_owned())
                    } else {
                        Ok(kids(p))
                    },
                    held
                ),
            ],
            [
                Sample {
                    bytes: 46,
                    unread: None,
                    foreign: Vec::new()
                },
                Sample {
                    bytes: 35,
                    unread: Some("emfile".to_owned()),
                    foreign: Vec::new()
                },
                Sample {
                    bytes: 34,
                    unread: Some("it can't list process 11's children: denied".to_owned()),
                    foreign: Vec::new()
                },
            ]
        );
    }

    #[test]
    fn says_a_process_proc_hides_from_it_is_unread_but_one_reaped_as_it_sampled_holds_none() {
        let hidden = |pid: u32| Ok((pid != 11).then_some(u64::from(pid)));
        let reaped = std::cell::Cell::new(false);
        assert_eq!(
            [
                tree_memory(1, 10, |p| Ok(kids(p)), hidden),
                tree_memory(
                    1,
                    10,
                    |p| Ok(kids(p)),
                    |pid| { Ok((pid != 10).then_some(u64::from(pid))) }
                ),
                tree_memory(
                    1,
                    10,
                    |p| if p == 10 && reaped.get() {
                        Ok(Some(vec![13]))
                    } else {
                        Ok(kids(p))
                    },
                    |pid| {
                        reaped.set(reaped.get() || pid == 11);
                        hidden(pid)
                    }
                ),
            ],
            [
                Sample {
                    bytes: 35,
                    unread: Some(
                        "/proc hides process 11, which process 10 still lists, from it (hidepid)"
                            .to_owned()
                    ),
                    foreign: Vec::new()
                },
                Sample {
                    bytes: 36,
                    unread: Some(
                        "/proc hides process 10, which process 1 still lists, from it (hidepid)"
                            .to_owned()
                    ),
                    foreign: Vec::new()
                },
                Sample {
                    bytes: 23,
                    unread: None,
                    foreign: Vec::new()
                },
            ]
        );
    }

    fn pids(pids: &[&str]) -> Vec<String> {
        pids.iter().map(|p| (*p).to_owned()).collect()
    }

    /// Reads each path `files` names its answer for, and finds no other.
    fn reader(
        files: &[(&'static str, io::Result<&'static str>)],
    ) -> impl Fn(&str) -> io::Result<String> {
        move |path| match files.iter().find(|(p, _)| *p == path) {
            Some((_, Ok(text))) => Ok((*text).to_owned()),
            Some((_, Err(e))) => Err(io::Error::from(e.kind())),
            None => Err(io::ErrorKind::NotFound.into()),
        }
    }

    #[test]
    fn names_each_process_listed_but_one_gone_before_its_name_was_read() {
        let files = [
            ("/proc/7/comm", Ok("tmux\n")),
            ("/proc/9/comm", Ok("sleep\n")),
        ];
        assert_eq!(
            names_of(
                &pids(&["7", "8", "9"]),
                || pids(&["7", "9"]),
                reader(&files)
            ),
            ["tmux", "sleep"]
        );
    }

    #[test]
    fn counts_a_listed_process_whose_proc_entry_is_hidden_as_hidepid_hides_another_users() {
        let files = [("/proc/7/comm", Ok("tmux\n"))];
        assert_eq!(
            names_of(&pids(&["7", "8"]), || pids(&["7", "8"]), reader(&files)),
            ["tmux", UNNAMED]
        );
    }

    #[test]
    fn counts_a_listed_process_whose_name_reads_empty_or_cant_be_read() {
        let read = |path: &str| match path {
            "/proc/7/comm" => Ok("\n".to_owned()),
            "/proc/8/comm" => Err(io::Error::from_raw_os_error(libc::EACCES)),
            "/proc/9/comm" => Err(io::Error::from_raw_os_error(libc::ESRCH)),
            "/proc/10/comm" => Ok("tmux\n".to_owned()),
            _ => Err(io::ErrorKind::NotFound.into()),
        };
        assert_eq!(
            names_of(
                &pids(&["7", "8", "9", "10"]),
                || pids(&["7", "8", "10"]),
                read
            ),
            [UNNAMED, UNNAMED, "tmux"]
        );
    }

    #[test]
    fn fails_a_run_on_a_process_of_another_user_that_lived_through_its_bound_but_not_a_brief_one() {
        let sample = |pids: &[u32]| Sample {
            bytes: 1,
            unread: None,
            foreign: pids.iter().map(|&pid| (pid, format!("p{pid}"))).collect(),
        };
        let mut weighed = Weighed::default();
        weighed.took(sample(&[7, 8]));
        for _ in 1..FOREIGN_SAMPLES - 1 {
            weighed.took(sample(&[8]));
        }
        let before = weighed.unread.clone();
        weighed.took(sample(&[8, 9]));
        weighed.took(sample(&[8]));
        assert_eq!(
            [before, weighed.unread],
            [
                None,
                Some(format!(
                    "process 8 (p8), which runs as another user, was in the run for {} and it \
                     can't read its memory",
                    format_duration(GROUP_SAMPLE * FOREIGN_SAMPLES)
                )),
            ]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn takes_a_refused_read_for_another_users_process_only_when_it_runs_as_one() {
        let os = io::Error::from_raw_os_error;
        let held = |read: io::Result<u64>, owner: io::Result<u32>| held_by(7, read, || owner, 501);
        assert_eq!(
            [
                held(Ok(4096), Ok(501)),
                held(Err(os(libc::ESRCH)), Ok(501)),
                held(Err(os(libc::EPERM)), Ok(0)),
                held(Err(os(libc::EPERM)), Ok(501)),
                held(Err(os(libc::EPERM)), Err(os(libc::ESRCH))),
                held(Err(os(libc::EPERM)), Err(os(libc::EIO))),
                held(Err(os(libc::EIO)), Ok(0)),
            ],
            [
                Ok(Held::Bytes(4096)),
                Ok(Held::Bytes(0)),
                Ok(Held::Foreign),
                Err(format!(
                    "it can't read the memory of process 7, though it runs as its own user: {}",
                    os(libc::EPERM)
                )),
                Ok(Held::Bytes(0)),
                Err(format!(
                    "it can't read the memory of process 7, nor whose it is: {}; {}",
                    os(libc::EPERM),
                    os(libc::EIO)
                )),
                Err(format!(
                    "it can't read the memory of process 7: {}",
                    os(libc::EIO)
                )),
            ]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn leaves_out_a_process_of_another_user_but_weighs_its_children_that_run_as_this_one() {
        let children = |pid: u32| {
            Ok(match pid {
                10 => vec![11, 12],
                11 => vec![13, 14],
                _ => vec![],
            })
        };
        let owner =
            |pid: u32| -> io::Result<u32> { Ok(if matches!(pid, 11 | 12 | 14) { 0 } else { 501 }) };
        let resident = |pid: u32| {
            if owner(pid)? == 501 {
                Ok(u64::from(pid))
            } else {
                Err(io::Error::from_raw_os_error(libc::EPERM))
            }
        };
        let name = |pid: u32| match pid {
            11 => Ok("sudo".to_owned()),
            _ => Err(io::Error::from_raw_os_error(libc::EPERM)),
        };
        assert_eq!(
            weigh_tree(10, 501, children, resident, owner, name),
            Sample {
                bytes: 23,
                unread: None,
                foreign: vec![
                    (12, "pid 12".to_owned()),
                    (11, "sudo".to_owned()),
                    (14, "pid 14".to_owned()),
                ],
            }
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn names_each_live_group_member_but_leaves_out_a_zombie() {
        let name = |pid: u32| match pid {
            7 => Ok("tmux".to_owned()),
            8 => Err(io::Error::from_raw_os_error(libc::ESRCH)),
            9 => Err(io::Error::from_raw_os_error(libc::EPERM)),
            _ => Ok(" ".to_owned()),
        };
        assert_eq!(live_names(&[7, 8, 9, 10], name), ["tmux", UNNAMED, UNNAMED]);
    }
}
