//! What each suite's container may use of the machine.

use std::fs;
use std::path::Path;

use crate::Refused;

/// Sets the CPUs a suite's container may use.
pub const CPUS_VAR: &str = "BZ_TEST_CPUS";
/// Sets the memory a suite's container may use, in GiB.
pub const MEMORY_VAR: &str = "BZ_TEST_MEMORY";

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// A number as JavaScript's `Number` reads a variable's text: blanks around it are ignored.
fn number(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

/// The CPUs a suite's container may use: half the machine, [`CPUS_VAR`] when set. A suite that
/// starts one busy process per core would otherwise take every core from the agents working on
/// the same machine, so the quota is what keeps a test run a guest rather than the owner.
///
/// # Errors
///
/// A set [`CPUS_VAR`] that is no number of CPUs, at least 0.1.
pub fn cpu_budget(set: Option<&str>, cores: usize) -> Result<String, Refused> {
    match set.filter(|text| !text.is_empty()) {
        Some(text) => number(text)
            .filter(|cpus| *cpus >= 0.1)
            .map(|cpus| cpus.to_string())
            .ok_or_else(|| Refused::Cpus(text.to_owned())),
        None => Ok((cores / 2).max(2).to_string()),
    }
}

/// The memory a suite's container may use, in bytes, swap included, [`MEMORY_VAR`] (in GiB) when
/// set. A test that runs away is then OOM-killed inside its container, never by the machine's own
/// OOM killer, which may pick any process on it. In the slice every capped run shares, whose cap
/// holds all the containers together, a container may have half the machine, as with its CPUs.
/// A run goes outside it only on a disposable host, where nothing else shares the machine, and
/// each container gets a quarter there.
///
/// # Errors
///
/// A set [`MEMORY_VAR`] that is no number of GiB, at least 1; or none set on a machine whose
/// memory is unknown, which would leave the container no cap at all.
pub fn memory_budget(
    set: Option<&str>,
    total: Option<u64>,
    in_slice: bool,
) -> Result<String, Refused> {
    match set.filter(|text| !text.is_empty()) {
        Some(text) => number(text)
            .filter(|gib| *gib >= 1.0)
            .map(|gib| whole(gib * GIB))
            .ok_or_else(|| Refused::Memory(text.to_owned())),
        None => total
            .map(|total| total / if in_slice { 2 } else { 4 })
            .filter(|share| *share > 0)
            .map(|share| share.to_string())
            .ok_or(Refused::NoMemory),
    }
}

/// A count of bytes, its fraction dropped, as a docker option reads it.
fn whole(bytes: f64) -> String {
    format!("{:.0}", bytes.floor())
}

/// A cgroup's `memory.max` in bytes, under the cgroup mount at `root`, or nothing where it is
/// unset (`max`) or can't be read.
#[must_use]
pub fn read_memory_max(root: &Path, cgroup: &str) -> Option<u64> {
    let path = format!("{}{cgroup}/memory.max", root.display());
    let max = fs::read_to_string(path).ok()?.trim().parse::<u64>().ok()?;
    (max > 0).then_some(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_a_suite_half_the_machines_cpus_and_never_fewer_than_two() {
        assert_eq!(cpu_budget(None, 16).unwrap(), "8");
        assert_eq!(cpu_budget(None, 7).unwrap(), "3");
        assert_eq!(cpu_budget(None, 2).unwrap(), "2");
        assert_eq!(cpu_budget(Some(""), 16).unwrap(), "8");
    }

    #[test]
    fn takes_the_cpus_it_is_set_to_down_to_a_tenth() {
        assert_eq!(cpu_budget(Some("3"), 16).unwrap(), "3");
        assert_eq!(cpu_budget(Some(" 2.5 "), 16).unwrap(), "2.5");
        assert_eq!(cpu_budget(Some("0.1"), 16).unwrap(), "0.1");
    }

    #[test]
    fn refuses_cpus_that_are_no_number_or_under_a_tenth() {
        for set in ["abc", "0.05", "0", "-1", "inf", "NaN"] {
            assert_eq!(
                cpu_budget(Some(set), 16),
                Err(Refused::Cpus(set.to_owned())),
                "{set}"
            );
        }
    }

    #[test]
    fn gives_a_suite_half_the_machines_memory_in_the_shared_slice_a_quarter_outside_it() {
        assert_eq!(memory_budget(None, Some(64), true).unwrap(), "32");
        assert_eq!(memory_budget(None, Some(64), false).unwrap(), "16");
        assert_eq!(memory_budget(None, Some(7), true).unwrap(), "3");
    }

    #[test]
    fn takes_the_memory_it_is_set_to_in_whole_bytes_of_gib() {
        assert_eq!(
            memory_budget(Some("5"), Some(64), true).unwrap(),
            "5368709120"
        );
        assert_eq!(
            memory_budget(Some("1.5"), Some(64), false).unwrap(),
            "1610612736"
        );
        assert_eq!(
            memory_budget(Some("1"), Some(64), true).unwrap(),
            "1073741824"
        );
        assert_eq!(
            memory_budget(Some("1.0000000009"), Some(64), true).unwrap(),
            "1073741824"
        );
    }

    #[test]
    fn refuses_to_guess_a_cap_on_a_machine_whose_memory_it_cant_read() {
        assert_eq!(memory_budget(None, None, true), Err(Refused::NoMemory));
        assert_eq!(memory_budget(None, None, false), Err(Refused::NoMemory));
        assert_eq!(memory_budget(None, Some(3), false), Err(Refused::NoMemory));
        assert_eq!(memory_budget(Some("2"), None, false).unwrap(), "2147483648");
    }

    #[test]
    fn refuses_memory_under_a_gib_or_no_number() {
        for set in ["0.5", "abc", "0"] {
            assert_eq!(
                memory_budget(Some(set), Some(64), true),
                Err(Refused::Memory(set.to_owned())),
                "{set}"
            );
        }
    }

    #[test]
    fn reads_memory_max_as_no_cap_where_it_says_max_and_as_its_bytes_where_it_has_one() {
        let root = std::env::temp_dir().join(format!("bz-cgroup-{}", std::process::id()));
        for (dir, max) in [
            ("uncapped", "max\n"),
            ("capped", "8589934592\n"),
            ("zero", "0\n"),
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
            fs::write(root.join(dir).join("memory.max"), max).unwrap();
        }
        let read = |cgroup| read_memory_max(&root, cgroup);
        let found = [
            read("/uncapped"),
            read("/capped"),
            read("/zero"),
            read("/missing"),
        ];
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, [None, Some(8_589_934_592), None, None]);
    }
}
