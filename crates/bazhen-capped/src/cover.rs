//! Whether a run in a sandbox is covered, on Linux: whether something will stop what its command
//! leaves behind once the sandbox goes. A run is covered when it runs in a systemd scope, its own by
//! its own probe or a capped one around it, as its cgroup says: stopping the scope stops all of it.
//! Or a capped that has proved it owns the run's PID namespace runs above it, so whatever escapes
//! comes to that capped, and ends with the namespace. A run with neither fails before its command
//! starts: in a sandbox nothing else stops what escapes it, and on the host nothing may.
//!
//! A run claims the namespace only when `BZ_CAPPED_OWNS_PID_NAMESPACE=1` asks it to, as the test
//! container's launch does, and only once it has proved it: a PID namespace of its own and its own
//! `/proc`, which hides no process; an init it knows as pid 1, whose only child is the run or one
//! of its ancestors, so the namespace ends when the run's line does; and no other capped alive in
//! the namespace. A capped entered into the namespace from outside, whose line reaches no pid 1,
//! never claims it. It then hands its command `BZ_CAPPED_OWNER`, its pid, start and binary, by
//! which a capped below it knows it is covered. No capped hands a command the claim, so only the
//! outermost one makes it.

use std::io;
use std::os::unix::fs::MetadataExt as _;

use crate::caps::{is_ancestor, read_file};
use crate::escape::{digits_of, whole_number};
use crate::read::stat_comm;
use crate::report::Mode;

/// Set to 1 where a capped may claim its PID namespace: the test container's launch sets it for the
/// container's command. No capped passes it on to its own.
pub const OWNS_ENV: &str = "BZ_CAPPED_OWNS_PID_NAMESPACE";

/// What the capped that owns the run's PID namespace hands its command: `pid:start:dev:ino`, its
/// pid, its start in clock ticks since boot, so a pid reused by another process isn't taken for
/// it, and the device and inode of its binary, so an ancestor that runs another, a make or a
/// shell, isn't either.
pub const OWNER_ENV: &str = "BZ_CAPPED_OWNER";

/// The inode of the PID namespace the host boots in, `PROC_PID_INIT_INO`: the same on every kernel.
const INITIAL_PID_NAMESPACE: u64 = 0xEFFF_FFFC;

/// The inits a container starts as pid 1, each of which reaps what comes to it and ends the
/// namespace when its child does: podman's and docker's `--init`, and the inits images ship.
pub const INITS: [&str; 5] = [
    "catatonit",
    "dumb-init",
    "docker-init",
    "podman-init",
    "tini",
];

/// capped's own command name, as `/proc/<pid>/stat` gives it.
const CAPPED: &str = "bazhen-capped";

/// What covers a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cover {
    /// The run is on the host, or acts as one, or on macOS: nothing to cover.
    Host,
    /// A systemd scope holds the run.
    Scope,
    /// A capped that owns the PID namespace runs above it.
    Below,
    /// The run owns its PID namespace, and hands its command this `pid:start:dev:ino`.
    Owner(String),
}

/// Proof that a run owns its PID namespace, which only `escapes` makes, and only for an owner: the
/// one thing that lets a run kill what escapes it.
#[derive(Debug, PartialEq, Eq)]
pub struct Owns(());

/// What a run does about the processes that escape it.
#[derive(Debug, PartialEq, Eq)]
pub enum Escapes {
    /// Nothing: systemd's scope stops them, or the owner above does, or, on macOS, nothing sees them.
    Left,
    /// Counts them and fails the run, but signals none: on the host, nothing proves a pid still
    /// names what the run started once the run has let it go.
    Counted,
    /// Counts them, fails the run and kills each: in the PID namespace the run owns, each comes to
    /// it, and a child it hasn't reaped can't be another process.
    Stopped(Owns),
}

/// What a run that `cover` covers does about what escapes it, on Linux when `linux`. Only this crate
/// calls it, so only a capped that claimed its namespace holds an `Owns`.
#[must_use]
pub(crate) fn escapes(cover: &Cover, linux: bool) -> Escapes {
    match cover {
        Cover::Host if linux => Escapes::Counted,
        Cover::Owner(_) => Escapes::Stopped(Owns(())),
        Cover::Host | Cover::Scope | Cover::Below => Escapes::Left,
    }
}

/// What covers a run, or why nothing does. `sandbox` is a Linux sandbox run that doesn't act as the
/// host; `mode` what `choose_mode` chose, and `refused` why systemd gave it no scope, if it said;
/// `below` reads `BZ_CAPPED_OWNER`, if set, and `claim` the run's claim to its namespace, if asked
/// for. A set `BZ_CAPPED_OWNER` that names no capped above fails, whatever the claim says: only a
/// run with none may claim.
///
/// # Errors
///
/// Why the run is uncovered.
pub fn cover(
    sandbox: bool,
    mode: Mode,
    refused: Option<&str>,
    below: impl FnOnce() -> Option<Result<(), String>>,
    claim: impl FnOnce() -> Option<Result<String, String>>,
) -> Result<Cover, String> {
    if !sandbox {
        return Ok(Cover::Host);
    }
    if matches!(mode, Mode::Scope | Mode::Through) {
        return Ok(Cover::Scope);
    }
    if let Some(below) = below() {
        return below.map(|()| Cover::Below);
    }
    match claim() {
        Some(claim) => claim.map(Cover::Owner),
        None => Err(format!(
            "systemd gave it no scope{}, no {OWNER_ENV} names a capped above it, and no \
             {OWNS_ENV}=1 asks it to own its PID namespace",
            refused.map_or_default(|why| format!(" ({why})"))
        )),
    }
}

/// Whether `value`, a `BZ_CAPPED_OWNER`, names a live capped above process `this`: an ancestor by
/// `parent`, whose start by `start` and binary by `exe`, its device and inode, are the ones `value`
/// gives.
///
/// # Errors
///
/// Why it doesn't.
pub fn owner_above(
    value: &str,
    this: u32,
    parent: impl Fn(u32) -> Option<u32>,
    start: impl Fn(u32) -> Option<u64>,
    exe: impl Fn(u32) -> Option<(u64, u64)>,
) -> Result<(), String> {
    let fields: Vec<&str> = value.split(':').collect();
    let named = match fields[..] {
        [pid, start, dev, ino] => whole_number(pid)
            .zip(digits_of::<u64>(start))
            .zip(digits_of::<u64>(dev).zip(digits_of::<u64>(ino))),
        _ => None,
    };
    let Some(((pid, started), binary)) = named else {
        return Err(format!(
            "its {OWNER_ENV} is no pid:start:dev:ino: {value:?}"
        ));
    };
    if !is_ancestor(pid, parent, this) {
        return Err(format!(
            "its {OWNER_ENV} names pid {pid}, which doesn't run above it"
        ));
    }
    if start(pid) != Some(started) {
        return Err(format!(
            "its {OWNER_ENV} names pid {pid}, which started at another time: not the capped that \
             set it"
        ));
    }
    if exe(pid) != Some(binary) {
        return Err(format!(
            "its {OWNER_ENV} names pid {pid}, which doesn't run the binary it names: not the \
             capped that set it"
        ));
    }
    Ok(())
}

/// What a run reads to claim its PID namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Namespace {
    /// The inode of `/proc/self/ns/pid`.
    pub pid_ns: Option<u64>,
    /// Whether `/proc/self/stat` gives the run's own pid, so `/proc` is its namespace's.
    pub own_proc: bool,
    /// Whether `/proc` may hide processes from the run (`hidepid`), or can't say.
    pub hides: bool,
    /// pid 1's command name.
    pub init: String,
    /// The run's ancestors, its parent first, up to pid 1, or to the 0 or unread parent that ends
    /// a line entered from outside the namespace.
    pub ancestors: Vec<u32>,
    /// pid 1's children, or why it can't read them all.
    pub init_children: Result<Vec<u32>, String>,
    /// The pids of the other live cappeds `/proc` lists, or why it can't list them all.
    pub others: Result<Vec<u32>, String>,
    /// The run's own start, in clock ticks since boot.
    pub start: Option<u64>,
    /// The device and inode of the run's own binary.
    pub exe: Option<(u64, u64)>,
}

/// Whether a run that reads `ns`, as process `pid`, owns its PID namespace: if so, the
/// `BZ_CAPPED_OWNER` it hands its command.
///
/// # Errors
///
/// Why it doesn't.
pub fn judge_claim(ns: &Namespace, pid: u32) -> Result<String, String> {
    match ns.pid_ns {
        None => return Err("it can't read its PID namespace".to_owned()),
        Some(INITIAL_PID_NAMESPACE) => {
            return Err("it runs in the host's PID namespace".to_owned());
        }
        Some(_) => {}
    }
    if !ns.own_proc {
        return Err("its /proc is another PID namespace's".to_owned());
    }
    if ns.hides {
        return Err(
            "its /proc may hide processes from it (hidepid), so it can't see another \
                    capped"
                .to_owned(),
        );
    }
    if !INITS.contains(&ns.init.as_str()) {
        return Err(format!(
            "its pid 1 is {}, none of the inits it knows ({})",
            ns.init,
            INITS.join(", ")
        ));
    }
    if ns.ancestors.last() != Some(&1) {
        return Err(
            "its line of parents reaches no pid 1: it was entered into the namespace from \
             outside, which needn't end when it does"
                .to_owned(),
        );
    }
    let on_line = ns.ancestors.iter().rev().nth(1).copied().unwrap_or(pid);
    let init_children = ns
        .init_children
        .as_ref()
        .map_err(|why| format!("it can't prove its pid 1 has no other child: {why}"))?;
    if *init_children != [on_line] {
        let pids = init_children.iter().map(u32::to_string).collect::<Vec<_>>();
        return Err(format!(
            "its pid 1's children are [{}], not only {on_line} on its line: the namespace \
             needn't end when it does",
            pids.join(", ")
        ));
    }
    let others = ns.others.as_ref().map_err(|why| {
        format!("it can't prove no other capped runs in its PID namespace: {why}")
    })?;
    if !others.is_empty() {
        let pids = others.iter().map(u32::to_string).collect::<Vec<_>>();
        return Err(format!(
            "another capped runs in its PID namespace: pid {}",
            pids.join(", ")
        ));
    }
    let start = ns.start.ok_or("it can't read its own start")?;
    let (dev, ino) = ns.exe.ok_or("it can't read its own binary")?;
    Ok(format!("{pid}:{start}:{dev}:{ino}"))
}

/// Whether the `/proc` that `mountinfo`, a `/proc/self/mountinfo`, mounts last may hide processes:
/// one mounted with a `hidepid` other than `0` or `off`, or none mounted at all.
#[must_use]
pub fn hides_pids(mountinfo: &str) -> bool {
    // Each line: id, parent, dev, root, mount point, ..., " - ", type, source, super options.
    let options = mountinfo.lines().rev().find_map(|line| {
        let (mount, after) = line.split_once(" - ")?;
        let mut fields = after.split(' ');
        (mount.split(' ').nth(4) == Some("/proc") && fields.next() == Some("proc"))
            .then(|| fields.nth(1))
    });
    let Some(Some(options)) = options else {
        return true;
    };
    options
        .split(',')
        .filter_map(|option| option.strip_prefix("hidepid="))
        .any(|value| !matches!(value, "0" | "off"))
}

/// The pids among `listed`, `/proc`'s entries, other than `own`, whose `stat` names a live capped.
/// A process gone, whose `stat` is no longer there, is skipped; any other entry or `stat` it can't
/// read fails it, since a capped could be behind it.
fn others_in(
    listed: Result<Vec<String>, String>,
    own: u32,
    stat: impl Fn(u32) -> io::Result<String>,
) -> Result<Vec<u32>, String> {
    let mut others = Vec::new();
    for pid in listed?.iter().filter_map(|name| whole_number(name)) {
        if pid == own {
            continue;
        }
        match stat(pid) {
            Ok(text) => {
                if stat_comm(&text) == CAPPED && !bazhen_pid::stat::has_exited(text.as_bytes()) {
                    others.push(pid);
                }
            }
            Err(e) if gone(&e) => {}
            Err(e) => return Err(format!("it can't read /proc/{pid}/stat: {e}")),
        }
    }
    Ok(others)
}

/// Whether an error reading a process's `/proc` files says the process is gone.
pub(crate) fn gone(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(3)
}

/// The children a process's threads, `tasks`, list in their `children` files, as `read` reads
/// each. A thread gone is skipped; any other list or read that fails, or a word that is no pid,
/// fails it, since a child could be behind it.
///
/// # Errors
///
/// Why it can't read them all.
pub fn children_in(
    tasks: io::Result<Vec<String>>,
    read: impl Fn(&str) -> io::Result<String>,
) -> Result<Vec<u32>, String> {
    let tasks = tasks.map_err(|e| format!("it can't list its threads: {e}"))?;
    let mut children = Vec::new();
    for task in tasks {
        let text = match read(&task) {
            Ok(text) => text,
            Err(e) if gone(&e) => continue,
            Err(e) => return Err(format!("it can't read thread {task}'s children: {e}")),
        };
        for word in text.split_whitespace() {
            children.push(
                whole_number(word)
                    .ok_or_else(|| format!("thread {task}'s children name {word:?}"))?,
            );
        }
    }
    Ok(children)
}

/// pid 1's children, from each of its threads' `children` file, or why it can't read them all.
fn init_children() -> Result<Vec<u32>, String> {
    let tasks = std::fs::read_dir("/proc/1/task").and_then(|dir| {
        dir.map(|task| task.map(|t| t.file_name().to_string_lossy().into_owned()))
            .collect()
    });
    children_in(tasks, |task| {
        std::fs::read_to_string(format!("/proc/1/task/{task}/children"))
    })
}

/// Whether `value`, an `OWNS_ENV`, asks the run to claim its namespace: only `1` does.
///
/// # Errors
///
/// When it isn't UTF-8.
fn asked_to_own(value: Option<std::ffi::OsString>) -> Result<bool, String> {
    value.map_or(Ok(false), |value| {
        value
            .into_string()
            .map(|v| v == "1")
            .map_err(|v| format!("its {OWNS_ENV} isn't UTF-8: {}", v.display()))
    })
}

/// `/proc`'s entries, or why it can't list each.
fn proc_entries() -> Result<Vec<String>, String> {
    let why = |e: io::Error| format!("it can't list /proc: {e}");
    std::fs::read_dir("/proc")
        .map_err(why)?
        .map(|entry| {
            entry
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .map_err(why)
        })
        .collect()
}

/// `own`'s ancestors by `parent`, its parent first, up to pid 1 or the first that isn't a pid of
/// the namespace's, 0 or unread; at most 4096, so a loop `parent` reads ends.
fn ancestors_of(own: u32, parent: impl Fn(u32) -> Option<u32>) -> Vec<u32> {
    let mut line = Vec::new();
    let mut at = own;
    while line.len() < 4096 {
        match parent(at) {
            Some(p) => {
                line.push(p);
                if p <= 1 {
                    break;
                }
                at = p;
            }
            None => break,
        }
    }
    line
}

/// The device and inode of the binary `/proc/<pid>/exe` names.
fn exe_of(pid: &str) -> Option<(u64, u64)> {
    std::fs::metadata(format!("/proc/{pid}/exe"))
        .ok()
        .map(|m| (m.dev(), m.ino()))
}

/// A `/proc/<pid>/stat`, read.
fn stat_of(pid: &str) -> Option<String> {
    read_file(&format!("/proc/{pid}/stat"))
}

/// The parent of `pid`, from its `/proc/<pid>/stat`.
fn parent_of(pid: u32) -> Option<u32> {
    let stat = stat_of(&pid.to_string())?;
    bazhen_pid::stat::parent_field(stat.as_bytes()).and_then(|p| u32::try_from(p).ok())
}

/// The start of `pid`, from its `/proc/<pid>/stat`.
fn start_of(pid: &str) -> Option<u64> {
    bazhen_pid::stat::start_ticks(stat_of(pid)?.as_bytes())
}

/// This run's namespace, as its `/proc` lists it.
fn namespace_here() -> Namespace {
    let own = std::process::id();
    let own_stat = stat_of("self").unwrap_or_default();
    let others = others_in(proc_entries(), own, |pid| {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
    });
    Namespace {
        pid_ns: std::fs::metadata("/proc/self/ns/pid").ok().map(|m| m.ino()),
        own_proc: bazhen_pid::stat::own_pid(own_stat.as_bytes())
            .is_some_and(|pid| u32::try_from(pid) == Ok(own)),
        hides: read_file("/proc/self/mountinfo").is_none_or(|text| hides_pids(&text)),
        init: stat_comm(&stat_of("1").unwrap_or_default()),
        ancestors: ancestors_of(own, parent_of),
        init_children: init_children(),
        others,
        start: start_of("self"),
        exe: exe_of("self"),
    }
}

/// What covers this run, as `cover` decides it with this process's environment and `/proc`. Only a
/// run, not a test binary, may claim its namespace.
///
/// # Errors
///
/// Why the run is uncovered.
pub fn cover_here(
    sandbox: bool,
    mode: Mode,
    refused: Option<&str>,
    test_binary: bool,
) -> Result<Cover, String> {
    cover(
        sandbox,
        mode,
        refused,
        || {
            std::env::var_os(OWNER_ENV).map(|value| {
                let value = value.into_string().map_err(|v| {
                    format!("its {OWNER_ENV} is no pid:start:dev:ino: {}", v.display())
                })?;
                owner_above(
                    &value,
                    std::process::id(),
                    parent_of,
                    |pid| start_of(&pid.to_string()),
                    |pid| exe_of(&pid.to_string()),
                )
            })
        },
        || {
            let claim = || {
                if test_binary {
                    Err("a test binary never owns its PID namespace".to_owned())
                } else {
                    judge_claim(&namespace_here(), std::process::id())
                }
            };
            match asked_to_own(std::env::var_os(OWNS_ENV)) {
                Ok(asked) => asked.then(claim),
                Err(why) => Some(Err(why)),
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn unread() -> Option<Result<(), String>> {
        panic!("read BZ_CAPPED_OWNER where nothing needed it")
    }

    fn unclaimed() -> Option<Result<String, String>> {
        panic!("claimed the namespace where nothing needed it")
    }

    #[test]
    fn only_a_namespace_owner_kills_what_escapes_and_the_host_only_counts() {
        let owner = Cover::Owner("7:9".to_owned());
        assert_eq!(
            [
                escapes(&Cover::Host, true),
                escapes(&Cover::Host, false),
                escapes(&Cover::Scope, true),
                escapes(&Cover::Below, true),
                escapes(&owner, true),
            ],
            [
                Escapes::Counted,
                Escapes::Left,
                Escapes::Left,
                Escapes::Left,
                Escapes::Stopped(Owns(())),
            ]
        );
    }

    #[test]
    fn covers_the_host_and_a_scope_without_reading_an_owner_or_a_claim() {
        for mode in [Mode::Scope, Mode::Through, Mode::Watched, Mode::Owned] {
            assert_eq!(cover(false, mode, None, unread, unclaimed), Ok(Cover::Host));
        }
        for mode in [Mode::Scope, Mode::Through] {
            assert_eq!(cover(true, mode, None, unread, unclaimed), Ok(Cover::Scope));
        }
    }

    #[test]
    fn covers_a_watched_sandbox_run_only_below_an_owner_or_as_one() {
        for (mode, refused) in [(Mode::Watched, None), (Mode::Owned, Some("busy"))] {
            assert_eq!(
                cover(true, mode, refused, || Some(Ok(())), unclaimed),
                Ok(Cover::Below)
            );
            assert_eq!(
                cover(true, mode, refused, || None, || Some(Ok("9:5".to_owned()))),
                Ok(Cover::Owner("9:5".to_owned()))
            );
            let why = cover(true, mode, refused, || None, || None).unwrap_err();
            assert!(why.contains("no scope"), "{why}");
        }
    }

    #[test]
    fn says_why_systemd_gave_an_uncovered_run_no_scope_when_it_said() {
        let uncovered = |refused| cover(true, Mode::Watched, refused, || None, || None);
        let why = "a probe scope wouldn't start: systemd-run failed: exit status: 1: busy";
        assert_eq!(
            [uncovered(Some(why)), uncovered(None)],
            [
                Err(format!(
                    "systemd gave it no scope ({why}), no {OWNER_ENV} names a capped above it, and \
                     no {OWNS_ENV}=1 asks it to own its PID namespace"
                )),
                Err(format!(
                    "systemd gave it no scope, no {OWNER_ENV} names a capped above it, and no \
                     {OWNS_ENV}=1 asks it to own its PID namespace"
                )),
            ]
        );
    }

    #[test]
    fn fails_a_run_whose_owner_names_none_above_it_and_then_claims_nothing() {
        let got = cover(
            true,
            Mode::Watched,
            None,
            || Some(Err("gone".to_owned())),
            unclaimed,
        );
        assert_eq!(got, Err("gone".to_owned()));
    }

    #[test]
    fn fails_a_run_whose_claim_fails() {
        let got = cover(
            true,
            Mode::Watched,
            None,
            || None,
            || Some(Err("no".to_owned())),
        );
        assert_eq!(got, Err("no".to_owned()));
    }

    /// 50's parents up to 1, with the start of each; 40 runs capped, binary 8:9, and 30 make.
    struct Line {
        parents: HashMap<u32, u32>,
        starts: HashMap<u32, u64>,
        binaries: HashMap<u32, (u64, u64)>,
    }

    fn above(value: &str) -> Result<(), String> {
        let line = Line {
            parents: HashMap::from([(50, 40), (40, 30), (30, 1), (60, 1)]),
            starts: HashMap::from([(30, 700), (40, 800), (60, 900)]),
            binaries: HashMap::from([(30, (8, 3)), (40, (8, 9)), (60, (8, 9))]),
        };
        owner_above(
            value,
            50,
            |p| line.parents.get(&p).copied(),
            |p| line.starts.get(&p).copied(),
            |p| line.binaries.get(&p).copied(),
        )
    }

    #[test]
    fn takes_an_owner_above_with_its_start_and_binary() {
        assert_eq!(above("40:800:8:9"), Ok(()));
        assert_eq!(above("30:700:8:3"), Ok(()));
    }

    #[test]
    fn refuses_an_owner_not_above_or_started_at_another_time_or_running_another_binary() {
        for value in ["60:900:8:9", "50:0:8:9", "1:1:1:1", "99:1:8:9"] {
            assert!(
                above(value).unwrap_err().contains("doesn't run above"),
                "{value}"
            );
        }
        assert!(above("40:801:8:9").unwrap_err().contains("another time"));
        for value in ["30:700:8:9", "40:800:8:3", "40:800:9:9"] {
            assert!(
                above(value).unwrap_err().contains("doesn't run the binary"),
                "{value}"
            );
        }
    }

    #[test]
    fn refuses_an_owner_that_is_no_pid_start_and_binary() {
        for value in [
            "",
            "40",
            "40:800",
            "40:800:8",
            ":800:8:9",
            "+40:800:8:9",
            "40:+800:8:9",
            "40:8 00:8:9",
            "40:800:x:9",
            "40:800:8:9:1",
        ] {
            assert!(
                above(value).unwrap_err().contains("no pid:start:dev:ino"),
                "{value:?}"
            );
        }
    }

    #[test]
    fn reads_a_hidepid_proc_or_none_as_one_that_may_hide() {
        let proc_with = |options: &str| {
            format!(
                "22 1 0:5 / / rw - overlay overlay rw\n\
                 25 22 0:21 / /proc rw,nosuid - proc proc {options}\n"
            )
        };
        assert!(!hides_pids(&proc_with("rw")));
        assert!(!hides_pids(&proc_with("rw,hidepid=0")));
        assert!(!hides_pids(&proc_with("rw,hidepid=off,subset=pid")));
        assert!(hides_pids(&proc_with("rw,hidepid=2")));
        assert!(hides_pids(&proc_with("rw,hidepid=invisible")));
        assert!(hides_pids("22 1 0:5 / / rw - overlay overlay rw\n"));
        let over = format!(
            "{}30 25 0:9 / /proc rw - proc proc rw,hidepid=1\n",
            proc_with("rw")
        );
        assert!(hides_pids(&over));
    }

    #[test]
    fn lists_the_other_live_cappeds_and_fails_on_any_entry_it_cant_read() {
        let stat = |pid: u32| match pid {
            5 => Ok("5 (bazhen-capped) S 1".to_owned()),
            6 => Ok("6 (bazhen-capped) Z 1".to_owned()),
            7 => Ok("7 (make) S 1".to_owned()),
            8 => Err(io::Error::from(io::ErrorKind::NotFound)),
            9 => Err(io::Error::from_raw_os_error(3)),
            _ => Err(io::Error::from(io::ErrorKind::PermissionDenied)),
        };
        let names = |pids: &[&str]| Ok(pids.iter().map(|p| (*p).to_owned()).collect());
        assert_eq!(
            others_in(names(&["self", "4", "5", "6", "7", "8", "9"]), 4, stat),
            Ok(vec![5])
        );
        let denied = others_in(names(&["5", "10"]), 4, stat).unwrap_err();
        assert!(denied.contains("can't read /proc/10/stat"), "{denied}");
        assert_eq!(
            others_in(Err("unlisted".to_owned()), 4, stat),
            Err("unlisted".to_owned())
        );
    }

    #[test]
    fn reads_every_threads_children_and_fails_on_any_it_cant_read() {
        let read = |task: &str| match task {
            "1" => Ok("7 ".to_owned()),
            "2" => Ok("8 9\n".to_owned()),
            "3" => Ok(String::new()),
            "4" => Err(io::Error::from(io::ErrorKind::NotFound)),
            "5" => Err(io::Error::from_raw_os_error(3)),
            "6" => Ok("8 x".to_owned()),
            _ => Err(io::Error::from(io::ErrorKind::PermissionDenied)),
        };
        let tasks = |names: &[&str]| Ok(names.iter().map(|n| (*n).to_owned()).collect());
        assert_eq!(
            children_in(tasks(&["1", "2", "3", "4", "5"]), read),
            Ok(vec![7, 8, 9])
        );
        let denied = children_in(tasks(&["1", "10"]), read).unwrap_err();
        assert!(
            denied.contains("can't read thread 10's children"),
            "{denied}"
        );
        let garbled = children_in(tasks(&["6"]), read).unwrap_err();
        assert!(garbled.contains("name \"x\""), "{garbled}");
        let unlisted = children_in(Err(io::Error::from(io::ErrorKind::PermissionDenied)), read);
        assert!(unlisted.unwrap_err().contains("can't list its threads"));
    }

    #[test]
    fn is_asked_to_own_only_by_a_1_and_fails_on_a_value_that_isnt_utf_8() {
        use std::os::unix::ffi::OsStringExt as _;

        assert_eq!(asked_to_own(None), Ok(false));
        assert_eq!(asked_to_own(Some("1".into())), Ok(true));
        assert_eq!(asked_to_own(Some("0".into())), Ok(false));
        let garbled = asked_to_own(Some(std::ffi::OsString::from_vec(vec![b'1', 0xff])));
        assert!(garbled.unwrap_err().contains("isn't UTF-8"));
    }

    #[test]
    fn follows_its_parents_to_pid_1_or_to_the_0_of_a_line_entered_from_outside() {
        let parents = HashMap::from([(9, 7), (7, 1), (20, 0), (30, 31), (31, 30)]);
        let parent = |p| parents.get(&p).copied();
        assert_eq!(ancestors_of(9, parent), [7, 1]);
        assert_eq!(ancestors_of(20, parent), [0]);
        assert_eq!(ancestors_of(5, parent), Vec::<u32>::new());
        assert_eq!(ancestors_of(30, parent).len(), 4096);
    }

    fn owned() -> Namespace {
        Namespace {
            pid_ns: Some(4_026_532_001),
            own_proc: true,
            hides: false,
            init: "podman-init".to_owned(),
            ancestors: vec![7, 1],
            init_children: Ok(vec![7]),
            others: Ok(Vec::new()),
            start: Some(1234),
            exe: Some((8, 9)),
        }
    }

    #[test]
    fn claims_a_namespace_it_owns_with_its_pid_and_start() {
        for init in INITS {
            let ns = Namespace {
                init: init.to_owned(),
                ..owned()
            };
            assert_eq!(judge_claim(&ns, 9), Ok("9:1234:8:9".to_owned()));
        }
        let child_of_init = Namespace {
            ancestors: vec![1],
            init_children: Ok(vec![9]),
            ..owned()
        };
        assert_eq!(judge_claim(&child_of_init, 9), Ok("9:1234:8:9".to_owned()));
    }

    fn refused<const N: usize>(cases: [(Namespace, &str); N]) {
        for (ns, why) in cases {
            let got = judge_claim(&ns, 9).unwrap_err();
            assert!(got.contains(why), "{got} for {ns:?}");
        }
    }

    #[test]
    fn refuses_a_claim_each_check_of_itself_and_its_proc_fails() {
        refused([
            (
                Namespace {
                    pid_ns: None,
                    ..owned()
                },
                "can't read its PID namespace",
            ),
            (
                Namespace {
                    pid_ns: Some(4_026_531_836),
                    ..owned()
                },
                "the host's PID namespace",
            ),
            (
                Namespace {
                    own_proc: false,
                    ..owned()
                },
                "another PID namespace's",
            ),
            (
                Namespace {
                    init: "sh".to_owned(),
                    ..owned()
                },
                "its pid 1 is sh",
            ),
            (
                Namespace {
                    init: "systemd".to_owned(),
                    ..owned()
                },
                "its pid 1 is systemd",
            ),
            (
                Namespace {
                    hides: true,
                    ..owned()
                },
                "(hidepid)",
            ),
            (
                Namespace {
                    start: None,
                    ..owned()
                },
                "its own start",
            ),
            (
                Namespace {
                    exe: None,
                    ..owned()
                },
                "its own binary",
            ),
        ]);
    }

    #[test]
    fn refuses_a_claim_whose_line_or_the_cappeds_beside_it_it_cant_prove() {
        refused([
            (
                Namespace {
                    others: Ok(vec![9, 12]),
                    ..owned()
                },
                "another capped runs in its PID namespace: pid 9, 12",
            ),
            (
                Namespace {
                    others: Err("it can't read /proc/12/stat".to_owned()),
                    ..owned()
                },
                "can't prove no other capped runs in its PID namespace: it can't read /proc/12/stat",
            ),
            (
                Namespace {
                    ancestors: vec![7, 0],
                    ..owned()
                },
                "reaches no pid 1",
            ),
            (
                Namespace {
                    ancestors: Vec::new(),
                    ..owned()
                },
                "reaches no pid 1",
            ),
            (
                Namespace {
                    init_children: Ok(vec![7, 30]),
                    ..owned()
                },
                "children are [7, 30], not only 7",
            ),
            (
                Namespace {
                    init_children: Ok(vec![30]),
                    ..owned()
                },
                "children are [30], not only 7",
            ),
            (
                Namespace {
                    init_children: Err("it can't read thread 1's children".to_owned()),
                    ..owned()
                },
                "can't prove its pid 1 has no other child: it can't read thread 1's children",
            ),
        ]);
    }
}
