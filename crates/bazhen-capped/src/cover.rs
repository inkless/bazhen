//! Whether a run in a sandbox is covered, on Linux: whether something will stop what its command
//! leaves behind once the sandbox goes. A run is covered when it runs in a systemd scope, its own by
//! its own probe or a capped one around it, as its cgroup says: stopping the scope stops all of it.
//! Or a capped that has proved it owns the run's PID namespace runs above it, so whatever escapes
//! comes to that capped, and ends with the namespace. A run with neither fails before its command
//! starts: in a sandbox nothing else stops what escapes it, and on the host nothing may.
//!
//! A run claims the namespace only when `BZ_CAPPED_OWNS_PID_NAMESPACE=1` asks it to, as the test
//! container's launch does, and only once it has proved it: a PID namespace of its own and its own
//! `/proc`, an init it knows as pid 1, and no other capped alive in the namespace. It then hands its
//! command `BZ_CAPPED_OWNER`, its pid and start, by which a capped below it knows it is covered. No
//! capped hands a command the claim, so only the outermost one makes it.

use std::os::unix::fs::MetadataExt as _;

use crate::caps::{is_ancestor, read_file};
use crate::escape::whole_number;
use crate::read::stat_comm;
use crate::report::Mode;

/// Set to 1 where a capped may claim its PID namespace: the test container's launch sets it for the
/// container's command. No capped passes it on to its own.
pub const OWNS_ENV: &str = "BZ_CAPPED_OWNS_PID_NAMESPACE";

/// What the capped that owns the run's PID namespace hands its command: `pid:start`, its pid and its
/// start in clock ticks since boot, so a pid reused by another process isn't taken for it.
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
    /// The run owns its PID namespace, and hands its command this `pid:start`.
    Owner(String),
}

/// What covers a run, or why nothing does. `sandbox` is a Linux sandbox run that doesn't act as the
/// host; `mode` what `choose_mode` chose; `below` reads `BZ_CAPPED_OWNER`, if set, and `claim` the
/// run's claim to its namespace, if asked for. A set `BZ_CAPPED_OWNER` that names no capped above
/// fails, whatever the claim says: only a run with none may claim.
///
/// # Errors
///
/// Why the run is uncovered.
pub fn cover(
    sandbox: bool,
    mode: Mode,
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
            "systemd gave it no scope, no {OWNER_ENV} names a capped above it, and no \
             {OWNS_ENV}=1 asks it to own its PID namespace"
        )),
    }
}

/// Whether `value`, a `BZ_CAPPED_OWNER`, names a live capped above process `this`: an ancestor by
/// `parent`, whose start by `start` is the one `value` gives.
///
/// # Errors
///
/// Why it doesn't.
pub fn owner_above(
    value: &str,
    this: u32,
    parent: impl Fn(u32) -> Option<u32>,
    start: impl Fn(u32) -> Option<u64>,
) -> Result<(), String> {
    let named = value
        .split_once(':')
        .and_then(|(pid, start)| Some((whole_number(pid)?, ticks(start)?)));
    let Some((pid, started)) = named else {
        return Err(format!("its {OWNER_ENV} is no pid:start: {value:?}"));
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
    Ok(())
}

/// `text` as clock ticks when it is ASCII digits alone.
fn ticks(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// What a run reads to claim its PID namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Namespace {
    /// The inode of `/proc/self/ns/pid`.
    pub pid_ns: Option<u64>,
    /// Whether `/proc/self/stat` gives the run's own pid, so `/proc` is its namespace's.
    pub own_proc: bool,
    /// pid 1's command name.
    pub init: String,
    /// The pids of the other live cappeds `/proc` lists.
    pub others: Vec<u32>,
    /// The run's own start, in clock ticks since boot.
    pub start: Option<u64>,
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
    if !INITS.contains(&ns.init.as_str()) {
        return Err(format!(
            "its pid 1 is {}, none of the inits it knows ({})",
            ns.init,
            INITS.join(", ")
        ));
    }
    if !ns.others.is_empty() {
        let pids = ns.others.iter().map(u32::to_string).collect::<Vec<_>>();
        return Err(format!(
            "another capped runs in its PID namespace: pid {}",
            pids.join(", ")
        ));
    }
    let start = ns.start.ok_or("it can't read its own start")?;
    Ok(format!("{pid}:{start}"))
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
    let others = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .filter_map(|entry| whole_number(entry.ok()?.file_name().to_str()?))
        .filter(|&pid| pid != own)
        .filter(|&pid| {
            stat_of(&pid.to_string()).is_some_and(|stat| {
                stat_comm(&stat) == CAPPED && !bazhen_pid::stat::has_exited(stat.as_bytes())
            })
        })
        .collect();
    Namespace {
        pid_ns: std::fs::metadata("/proc/self/ns/pid").ok().map(|m| m.ino()),
        own_proc: bazhen_pid::stat::own_pid(own_stat.as_bytes())
            .is_some_and(|pid| u32::try_from(pid) == Ok(own)),
        init: stat_comm(&stat_of("1").unwrap_or_default()),
        others,
        start: start_of("self"),
    }
}

/// What covers this run, as `cover` decides it with this process's environment and `/proc`. Only a
/// run, not a test binary, may claim its namespace.
///
/// # Errors
///
/// Why the run is uncovered.
pub fn cover_here(sandbox: bool, mode: Mode, test_binary: bool) -> Result<Cover, String> {
    let env = |name| std::env::var(name).ok();
    cover(
        sandbox,
        mode,
        || {
            env(OWNER_ENV).map(|value| {
                owner_above(&value, std::process::id(), parent_of, |pid| {
                    start_of(&pid.to_string())
                })
            })
        },
        || {
            (env(OWNS_ENV).as_deref() == Some("1")).then(|| {
                if test_binary {
                    Err("a test binary never owns its PID namespace".to_owned())
                } else {
                    judge_claim(&namespace_here(), std::process::id())
                }
            })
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
    fn covers_the_host_and_a_scope_without_reading_an_owner_or_a_claim() {
        for mode in [Mode::Scope, Mode::Through, Mode::Watched, Mode::Owned] {
            assert_eq!(cover(false, mode, unread, unclaimed), Ok(Cover::Host));
        }
        for mode in [Mode::Scope, Mode::Through] {
            assert_eq!(cover(true, mode, unread, unclaimed), Ok(Cover::Scope));
        }
    }

    #[test]
    fn covers_a_watched_sandbox_run_only_below_an_owner_or_as_one() {
        for mode in [Mode::Watched, Mode::Owned] {
            assert_eq!(
                cover(true, mode, || Some(Ok(())), unclaimed),
                Ok(Cover::Below)
            );
            assert_eq!(
                cover(true, mode, || None, || Some(Ok("9:5".to_owned()))),
                Ok(Cover::Owner("9:5".to_owned()))
            );
            let why = cover(true, mode, || None, || None).unwrap_err();
            assert!(why.contains("no scope"), "{why}");
        }
    }

    #[test]
    fn fails_a_run_whose_owner_names_none_above_it_and_then_claims_nothing() {
        let got = cover(
            true,
            Mode::Watched,
            || Some(Err("gone".to_owned())),
            unclaimed,
        );
        assert_eq!(got, Err("gone".to_owned()));
    }

    #[test]
    fn fails_a_run_whose_claim_fails() {
        let got = cover(true, Mode::Watched, || None, || Some(Err("no".to_owned())));
        assert_eq!(got, Err("no".to_owned()));
    }

    /// 50's parents up to 1, with the start of each.
    fn line() -> (HashMap<u32, u32>, HashMap<u32, u64>) {
        let parents = HashMap::from([(50, 40), (40, 30), (30, 1), (60, 1)]);
        let starts = HashMap::from([(30, 700), (40, 800), (60, 900)]);
        (parents, starts)
    }

    fn above(value: &str) -> Result<(), String> {
        let (parents, starts) = line();
        owner_above(
            value,
            50,
            |p| parents.get(&p).copied(),
            |p| starts.get(&p).copied(),
        )
    }

    #[test]
    fn takes_an_owner_above_with_its_start() {
        assert_eq!(above("30:700"), Ok(()));
        assert_eq!(above("40:800"), Ok(()));
    }

    #[test]
    fn refuses_an_owner_not_above_or_started_at_another_time() {
        for value in ["60:900", "50:0", "1:1", "99:1"] {
            assert!(
                above(value).unwrap_err().contains("doesn't run above"),
                "{value}"
            );
        }
        assert!(above("30:701").unwrap_err().contains("another time"));
    }

    #[test]
    fn refuses_an_owner_that_is_no_pid_and_start() {
        for value in [
            "", "30", "30:", ":700", "+30:700", "30:+700", "30:7 00", "30:700:1",
        ] {
            assert!(
                above(value).unwrap_err().contains("no pid:start"),
                "{value:?}"
            );
        }
    }

    fn owned() -> Namespace {
        Namespace {
            pid_ns: Some(4_026_532_001),
            own_proc: true,
            init: "podman-init".to_owned(),
            others: Vec::new(),
            start: Some(1234),
        }
    }

    #[test]
    fn claims_a_namespace_it_owns_with_its_pid_and_start() {
        for init in INITS {
            let ns = Namespace {
                init: init.to_owned(),
                ..owned()
            };
            assert_eq!(judge_claim(&ns, 9), Ok("9:1234".to_owned()));
        }
    }

    #[test]
    fn refuses_a_claim_each_check_fails() {
        let cases = [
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
                    others: vec![9, 12],
                    ..owned()
                },
                "another capped runs in its PID namespace: pid 9, 12",
            ),
            (
                Namespace {
                    start: None,
                    ..owned()
                },
                "its own start",
            ),
        ];
        for (ns, why) in cases {
            let got = judge_claim(&ns, 9).unwrap_err();
            assert!(got.contains(why), "{got} for {ns:?}");
        }
    }
}
