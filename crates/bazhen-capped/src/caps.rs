//! A run's caps: how much memory it may have, where systemd puts it, and whether this process is
//! already inside a capped run.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bazhen_cgroup::cgroup_of;
use bazhen_host_guard::scope::scope_args;
use bazhen_rails::SLICE;

use crate::args::Cap;
use crate::leaves::LEAVES;
use crate::probe::MIN_SYSTEMD;

const UNIT_PREFIX: &str = "bazhen-capped-";
const MIB: u64 = 1024 * 1024;
/// The largest whole number JavaScript's `Number.isSafeInteger` takes, which the limits were read
/// as before, kept so a limit reads the same.
const SAFE_MAX: u64 = (1 << 53) - 1;
/// Names the variable a capped run hands its children: `<mode>:<unit or watchdog pid>`.
pub const CAPPED_ENV: &str = "BZ_CAPPED";

/// Reads a file whole as text, or nothing when it can't.
pub type Read<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Reads `path` from the file system, a byte that isn't UTF-8 read as U+FFFD: a process's name in
/// `/proc` is raw bytes, which the kernel cuts at 15, mid-character, and a file read as nothing would
/// hide its process from the run's count and its cap.
#[must_use]
pub fn read_file(path: &str) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

// Whole MiB: a multiple of every page size, so a cap reads back from the kernel as it was set.
const fn whole_mib(bytes: u64) -> u64 {
    bytes / MIB * MIB
}

/// `n` times `num / den`, rounded down, without overflow.
fn share(n: u64, num: u64, den: u64) -> u64 {
    u64::try_from(u128::from(n) * u128::from(num) / u128::from(den)).unwrap_or(u64::MAX)
}

/// A run's own cap, at most half the machine, and at most 90% of a memory limit on a cgroup it
/// runs in. In a container the machine's memory is the host's, and a cap above the container's
/// own limit would never fire before the container's OOM. The container's limit is this run's
/// budget already, so only the margin a cap needs to fire first comes off it.
#[must_use]
pub fn clamp_memory(bytes: u64, total: u64, cgroup: Option<u64>) -> u64 {
    let cgroup = cgroup.map_or(u64::MAX, |limit| share(limit, 9, 10));
    whole_mib(bytes.min(total / 2).min(cgroup))
}

/// What all capped runs together may use: half the machine. The other half is for what runs beside
/// them, such as an editor, a browser and agents. A run's own cap may be as large.
#[must_use]
pub fn slice_memory(total: u64) -> u64 {
    whole_mib(total / 2)
}

/// A `memory.max` that is a limit: a whole number above 0, not `max`.
fn limit(text: Option<String>) -> Option<u64> {
    text?
        .trim()
        .parse()
        .ok()
        .filter(|&n| n > 0 && n <= SAFE_MAX)
}

pub(crate) fn own_cgroup(read: Read<'_>) -> Option<String> {
    cgroup_of(read("/proc/self/cgroup")?.as_bytes()).map(str::to_owned)
}

/// The smallest `memory.max` on the way from this process's cgroup up to the root, or none: in a
/// container's own cgroup namespace its path is `/`, whose `memory.max` is the container's.
#[must_use]
pub fn cgroup_limit(read: Read<'_>) -> Option<u64> {
    let path = own_cgroup(read)?;
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    (0..=parts.len())
        .rev()
        .filter_map(|depth| {
            let dir = parts.get(..depth).unwrap_or_default().join("/");
            let slash = if dir.is_empty() { "" } else { "/" };
            limit(read(&format!("/sys/fs/cgroup{slash}{dir}/memory.max")))
        })
        .min()
}

/// Whether a cgroup's last component is a capped run's scope: `bazhen-capped-<word chars or ->.scope`.
fn is_capped_unit(name: &str) -> bool {
    name.strip_prefix(UNIT_PREFIX)
        .and_then(|rest| rest.strip_suffix(".scope"))
        .is_some_and(|id| {
            !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        })
}

/// The capped scope this process runs in, in either of its two cgroups, as `/proc/self/cgroup`
/// names it; none outside one.
pub(crate) fn scope_cgroup(read: Read<'_>) -> Option<String> {
    let path = own_cgroup(read)?;
    let scope = LEAVES.scope_of(&path);
    let mut parts = scope.rsplit('/');
    let (unit, slice) = (parts.next()?, parts.next()?);
    (is_capped_unit(unit) && slice == SLICE).then(|| scope.to_owned())
}

/// The capped scope this process runs in itself, in neither of its two cgroups yet, as a
/// directory: the one cgroup `--in-scope` may split. None anywhere else, so run outside a capped
/// scope it makes no cgroup in whatever cgroup it was started in.
#[must_use]
pub fn unsplit_scope(read: Read<'_>) -> Option<PathBuf> {
    let scope = scope_cgroup(read)?;
    (own_cgroup(read)? == scope)
        .then(|| Path::new(bazhen_cgroup::CGROUP_ROOT).join(scope.trim_start_matches('/')))
}

/// The memory cap of the capped scope this process runs in, read from the kernel rather than the
/// environment, which anything can set; none outside one.
#[must_use]
pub fn capped_scope(read: Read<'_>) -> Option<u64> {
    let scope = scope_cgroup(read)?;
    limit(read(&format!("/sys/fs/cgroup{scope}/memory.max")))
}

/// systemd-run's argv for `command` in a capped scope `unit` in the shared slice. The command runs
/// as given: systemd-run expands no `${…}` in it.
#[must_use]
pub fn scope_argv(unit: &str, cap: Cap, command: &str, args: &[String]) -> Vec<String> {
    let runtime = cap.time.as_secs() + u64::from(cap.time.subsec_nanos() > 0);
    let properties = [
        format!("MemoryMax={}", cap.memory),
        "MemorySwapMax=0".to_owned(),
        // The scope's cgroup is this user's to split, into the runner's and its tests'.
        "Delegate=yes".to_owned(),
        "OOMPolicy=continue".to_owned(),
        format!("RuntimeMaxSec={runtime}"),
        "TimeoutStopSec=10".to_owned(),
        // A scope that failed (timed out, or killed) would otherwise stay listed until reset.
        "CollectMode=inactive-or-failed".to_owned(),
    ];
    // Capped refuses any systemd before MIN_SYSTEMD, so every scope it starts is on one at least.
    let mut line = scope_args(unit, SLICE, &properties, MIN_SYSTEMD);
    line.push(command.to_owned());
    line.extend_from_slice(args);
    line
}

/// Whether `pid` is an ancestor of `this`, walking parent pids up to init.
pub fn is_ancestor(pid: u32, parent: impl Fn(u32) -> Option<u32>, this: u32) -> bool {
    let mut seen = HashSet::new();
    let mut at = parent(this);
    while let Some(p) = at.filter(|&p| p > 1 && seen.insert(p)) {
        if p == pid {
            return true;
        }
        at = parent(p);
    }
    false
}

/// The watchdog a watched run hands its children, if `capped` (the variable's value) names a live
/// ancestor of this process: one left over from another run, or set by hand, names some other
/// process.
pub fn fallback_watchdog(
    capped: Option<&str>,
    alive: impl Fn(u32) -> bool,
    ancestor: impl Fn(u32) -> bool,
) -> Option<u32> {
    let digits = capped?.strip_prefix("fallback:")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let pid: u32 = digits.parse().ok()?;
    (pid > 1 && alive(pid) && ancestor(pid)).then_some(pid)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::Duration;

    use super::*;

    const GIB: u64 = 1024 * MIB;
    const SCOPE: &str = "/user.slice/user-1000.slice/user@1000.service/bazhen.slice/bazhen-tests.slice/bazhen-capped-42-1.scope";

    fn reader(files: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
        let files: HashMap<String, String> = files
            .iter()
            .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
            .collect();
        move |path| files.get(path).cloned()
    }

    #[test]
    fn holds_a_run_to_90_percent_of_a_cgroups_limit_and_half_the_machine() {
        assert_eq!(clamp_memory(8 * GIB, 64 * GIB, Some(5 * GIB)), 9 * GIB / 2);
        assert_eq!(clamp_memory(8 * GIB, 16 * GIB, None), 8 * GIB);
        assert_eq!(clamp_memory(24 * GIB, 16 * GIB, None), 8 * GIB);
        assert_eq!(clamp_memory(4 * GIB, 64 * GIB, None), 4 * GIB);
    }

    #[test]
    fn reads_the_smallest_memory_limit_of_the_cgroups_a_process_runs_in() {
        let four = (4 * GIB).to_string();
        let eight = (8 * GIB).to_string();
        let read = reader(&[
            ("/proc/self/cgroup", "0::/a/b\n"),
            ("/sys/fs/cgroup/a/b/memory.max", "max\n"),
            ("/sys/fs/cgroup/a/memory.max", &four),
            ("/sys/fs/cgroup/memory.max", &eight),
        ]);
        assert_eq!(cgroup_limit(&read), Some(4 * GIB));
        let root = reader(&[
            ("/proc/self/cgroup", "0::/\n"),
            ("/sys/fs/cgroup/memory.max", &four),
        ]);
        assert_eq!(cgroup_limit(&root), Some(4 * GIB));
        assert_eq!(cgroup_limit(&reader(&[])), None);
    }

    #[test]
    fn holds_every_run_together_below_the_whole_machine_in_whole_pages() {
        assert_eq!(slice_memory(10 * GIB), 5 * GIB);
        assert_eq!(slice_memory(10 * GIB + 12_345) % MIB, 0);
        assert_eq!(clamp_memory(10 * GIB, 7 * GIB + 3, None) % MIB, 0);
    }

    #[test]
    fn asks_systemd_to_kill_only_the_biggest_process_without_swap_and_to_forget_a_failed_scope() {
        let cap = Cap {
            memory: 8 * GIB,
            time: Duration::from_mins(20),
        };
        let argv = scope_argv("u.scope", cap, "vitest", &["run".to_owned()]);
        let memory = format!("MemoryMax={}", 8 * GIB);
        for word in [
            "--slice=bazhen-tests.slice",
            &memory,
            "MemorySwapMax=0",
            "OOMPolicy=continue",
            "Delegate=yes",
            "RuntimeMaxSec=1200",
            "CollectMode=inactive-or-failed",
        ] {
            assert!(argv.iter().any(|a| a == word), "{word}");
        }
        assert_eq!(
            argv.get(argv.len() - 3..),
            Some(["--", "vitest", "run"].map(str::to_owned).as_slice())
        );
    }

    #[test]
    fn leaves_a_commands_dollar_signs_to_the_command() {
        let cap = Cap {
            memory: GIB,
            time: Duration::from_mins(1),
        };
        let argv = scope_argv(
            "u.scope",
            cap,
            "sh",
            &["-c".to_owned(), "echo ${x}".to_owned()],
        );
        let off = argv.iter().position(|a| a == "--expand-environment=no");
        let end = argv.iter().position(|a| a == "--");
        assert!(off.is_some() && off < end, "{argv:?}");
        let named = argv
            .iter()
            .filter(|a| a.starts_with("--expand-environment"))
            .count();
        assert_eq!(named, 1, "{argv:?}");
    }

    #[test]
    fn reads_a_capped_scopes_own_cap_and_isnt_fooled_by_a_name_alone() {
        let cgroup = format!("0::{SCOPE}\n");
        let max = format!("/sys/fs/cgroup{SCOPE}/memory.max");
        assert_eq!(
            capped_scope(&reader(&[
                ("/proc/self/cgroup", &cgroup),
                (&max, "8589934592\n")
            ])),
            Some(8 * GIB)
        );
        assert_eq!(
            capped_scope(&reader(&[("/proc/self/cgroup", &cgroup), (&max, "max\n")])),
            None
        );
        let elsewhere = SCOPE.replace("bazhen-tests.slice", "app.slice");
        let cgroup = format!("0::{elsewhere}\n");
        let max = format!("/sys/fs/cgroup{elsewhere}/memory.max");
        assert_eq!(
            capped_scope(&reader(&[
                ("/proc/self/cgroup", &cgroup),
                (&max, "8589934592\n")
            ])),
            None
        );
    }

    #[test]
    fn reads_the_scopes_cap_from_either_of_its_cgroups_and_no_other() {
        let max = format!("/sys/fs/cgroup{SCOPE}/memory.max");
        let cap = |cgroup: &str| {
            let cgroup = format!("0::{cgroup}\n");
            capped_scope(&reader(&[
                ("/proc/self/cgroup", &cgroup),
                (&max, "8589934592\n"),
            ]))
        };
        assert_eq!(cap(&format!("{SCOPE}/runner")), Some(8 * GIB));
        assert_eq!(cap(&format!("{SCOPE}/tests")), Some(8 * GIB));
        assert_eq!(cap(&format!("{SCOPE}/tests/deeper")), None);
        assert_eq!(cap(&format!("{SCOPE}/holder")), None);
    }

    #[test]
    fn splits_only_a_capped_scope_it_runs_in_itself() {
        let unsplit = |cgroup: &str| {
            let cgroup = format!("0::{cgroup}\n");
            unsplit_scope(&reader(&[("/proc/self/cgroup", &cgroup)]))
        };
        assert_eq!(
            unsplit(SCOPE),
            Some(PathBuf::from(format!("/sys/fs/cgroup{SCOPE}")))
        );
        assert_eq!(unsplit(&format!("{SCOPE}/runner")), None);
        assert_eq!(unsplit(&format!("{SCOPE}/tests")), None);
        assert_eq!(
            unsplit("/user.slice/user-1000.slice/user@1000.service/app.slice/term.scope"),
            None
        );
        assert_eq!(
            unsplit(&SCOPE.replace("bazhen-tests.slice", "app.slice")),
            None
        );
    }

    #[test]
    fn trusts_a_watched_runs_variable_only_while_its_watchdog_lives_as_an_ancestor() {
        let yes = |_| true;
        let no = |_| false;
        assert_eq!(
            fallback_watchdog(Some("fallback:4242"), yes, yes),
            Some(4242)
        );
        assert_eq!(fallback_watchdog(Some("fallback:4242"), no, yes), None);
        assert_eq!(fallback_watchdog(Some("fallback:4242"), yes, no), None);
        assert_eq!(fallback_watchdog(Some("systemd:4242"), yes, yes), None);
        assert_eq!(fallback_watchdog(Some("fallback:1"), yes, yes), None);
        assert_eq!(fallback_watchdog(None, yes, yes), None);
    }

    #[test]
    fn finds_an_ancestor_by_walking_parent_pids_and_stops_at_init_or_a_loop() {
        let parents: HashMap<u32, u32> = [(50, 40), (40, 30), (30, 1), (60, 61), (61, 60)].into();
        let parent = |pid| parents.get(&pid).copied();
        assert!(is_ancestor(30, parent, 50));
        assert!(is_ancestor(40, parent, 50));
        for pid in [50, 1, 99] {
            assert!(!is_ancestor(pid, parent, 50), "{pid}");
        }
        assert!(!is_ancestor(99, parent, 60));
    }
}
