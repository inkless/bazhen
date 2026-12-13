//! A capped scope's two cgroups: `runner/`, for the command and all it starts but tests, and
//! `tests/`, for each test binary, capped below the scope. Past the scope's cap the kernel kills in
//! the whole scope, and memory a killed test leaves charged for a moment after it has left the task
//! list takes the next process to charge a page: the runner, as a second kill. Past `tests/`'s cap
//! it kills only in `tests/`, and the runner charges the scope, which has room above it.
//!
//! The scope's command is this binary, in the mode `--in-scope <tests max> -- <command> [args...]`:
//! it makes the two cgroups, moves itself into `runner/`, then execs the command with its own pid,
//! so nothing in the scope runs before both exist.

use std::io;
use std::path::{Path, PathBuf};

use bazhen_cgroup::{Caps, Leaves};

use crate::args::Usage;

/// What the scope's command starts with: the mode that makes the two cgroups first.
pub const IN_SCOPE_FLAG: &str = "--in-scope";

/// A capped scope's two cgroups.
pub const LEAVES: Leaves = Leaves {
    own: "runner",
    child: "tests",
};

/// What a run's scope holds above its tests' cap, for the runner: nextest, cargo, and each test's
/// own capped. CI's suite runs measured the runner's anonymous memory at up to 181 MiB while its
/// tests ran, so this leaves it nearly three times that. At most a quarter of the run's cap, so a
/// small run's tests keep most of it.
pub const RUNNER_ROOM: u64 = 512 * MIB;

/// How a run in its own scope ends when a cgroup step refuses: before its command ran, as a
/// shell's 125 says of a command it couldn't set up.
pub const REFUSED: u8 = 125;

const MIB: u64 = 1024 * 1024;

/// The cap on a run's tests: the run's cap less the runner's room, in whole MiB.
#[must_use]
pub const fn tests_memory(cap: u64) -> u64 {
    let room = if RUNNER_ROOM < cap / 4 {
        RUNNER_ROOM
    } else {
        cap / 4
    };
    (cap - room) / MIB * MIB
}

/// The arguments the scope runs this binary with for `command` in a run capped at `cap`: make the
/// two cgroups, then run it.
#[must_use]
pub fn in_scope_args(cap: u64, command: &str, args: &[String]) -> Vec<String> {
    let mut line = vec![
        IN_SCOPE_FLAG.to_owned(),
        tests_memory(cap).to_string(),
        "--".to_owned(),
        command.to_owned(),
    ];
    line.extend_from_slice(args);
    line
}

/// The tests' cap and the command, from an argv that starts with [`IN_SCOPE_FLAG`]; `None` for one
/// that doesn't.
///
/// # Errors
///
/// `Usage::Shape` for anything but `--in-scope <bytes> -- <command> [args...]`, which a run never
/// passes.
pub fn split_in_scope(argv: &[String]) -> Option<Result<(u64, &[String]), Usage>> {
    let [flag, rest @ ..] = argv else {
        return None;
    };
    if flag != IN_SCOPE_FLAG {
        return None;
    }
    Some(match rest {
        [max, dashes, command @ ..] if dashes == "--" && !command.is_empty() => max
            .parse::<u64>()
            .ok()
            .filter(|&n| n > 0)
            .map(|n| (n, command))
            .ok_or(Usage::Shape),
        _ => Err(Usage::Shape),
    })
}

/// Makes the scope's two cgroups, with `tests/` capped at `tests_max` with no swap, and moves this
/// process into `runner/`. `scope` names the capped scope this process runs in itself, and fails
/// anywhere else ([`crate::unsplit_scope`]); `make` makes the two in it, as
/// [`bazhen_cgroup::make_leaves`] does.
///
/// # Errors
///
/// What refused, for the run to print before it exits [`REFUSED`] with its command unrun.
pub fn enter_leaves(
    tests_max: u64,
    scope: impl FnOnce() -> io::Result<PathBuf>,
    make: impl FnOnce(&Path, Leaves, Caps) -> io::Result<()>,
) -> Result<(), String> {
    let scope = scope().map_err(|e| format!("couldn't find its scope's cgroup: {e}"))?;
    let caps = Caps {
        memory_max: Some(tests_max),
        swap_max: Some(0),
    };
    make(&scope, LEAVES, caps).map_err(|e| {
        format!(
            "couldn't make its tests' cgroup in {}, which systemd delegates to it: {e}",
            scope.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io;
    use std::path::{Path, PathBuf};

    use super::*;

    const GIB: u64 = 1024 * MIB;

    fn words(argv: &[&str]) -> Vec<String> {
        argv.iter().map(|&w| w.to_owned()).collect()
    }

    #[test]
    fn leaves_the_runner_its_room_and_a_small_run_most_of_its_cap() {
        assert_eq!(tests_memory(8 * GIB), 8 * GIB - 512 * MIB);
        assert_eq!(tests_memory(2 * GIB), 2 * GIB - 512 * MIB);
        assert_eq!(tests_memory(GIB), GIB - 256 * MIB);
        assert_eq!(tests_memory(128 * MIB), 96 * MIB);
        assert_eq!(tests_memory(64 * MIB), 48 * MIB);
    }

    #[test]
    fn never_caps_the_tests_above_the_run_nor_off_a_whole_mib() {
        for cap in [
            64 * MIB,
            100 * MIB + 1,
            128 * MIB,
            GIB,
            6 * GIB,
            64 * GIB,
            u64::MAX,
        ] {
            let tests = tests_memory(cap);
            assert!(tests < cap, "{cap}");
            assert!(tests >= cap / 4 * 3 - MIB, "{cap}");
            assert_eq!(tests % MIB, 0, "{cap}");
        }
    }

    #[test]
    fn hands_the_command_as_given_after_the_tests_cap() {
        let argv = in_scope_args(128 * MIB, "sh", &words(&["-c", "echo ${x}"]));
        assert_eq!(
            argv,
            words(&["--in-scope", "100663296", "--", "sh", "-c", "echo ${x}"])
        );
        let (max, command) = split_in_scope(&argv).unwrap().unwrap();
        assert_eq!(max, 96 * MIB);
        assert_eq!(command, words(&["sh", "-c", "echo ${x}"]));
    }

    #[test]
    fn takes_only_a_whole_tests_cap_and_a_command() {
        assert!(split_in_scope(&words(&["--memory", "8G"])).is_none());
        assert!(split_in_scope(&[]).is_none());
        for argv in [
            &["--in-scope"][..],
            &["--in-scope", "100", "--"],
            &["--in-scope", "100", "x"],
            &["--in-scope", "0", "--", "x"],
            &["--in-scope", "1M", "--", "x"],
            &["--in-scope", "--", "x"],
        ] {
            assert!(
                matches!(split_in_scope(&words(argv)), Some(Err(Usage::Shape))),
                "{argv:?}"
            );
        }
    }

    #[test]
    fn caps_the_tests_without_swap_in_the_scope_it_runs_in() {
        let made = RefCell::new(None);
        enter_leaves(
            96 * MIB,
            || Ok(PathBuf::from("/sys/fs/cgroup/s.scope")),
            |scope, leaves, caps| {
                *made.borrow_mut() = Some((scope.to_owned(), leaves, caps));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            made.into_inner(),
            Some((
                PathBuf::from("/sys/fs/cgroup/s.scope"),
                LEAVES,
                Caps {
                    memory_max: Some(96 * MIB),
                    swap_max: Some(0),
                }
            ))
        );
    }

    #[test]
    fn names_the_scope_a_refused_step_was_in() {
        let refused = enter_leaves(
            MIB,
            || Ok(PathBuf::from("/sys/fs/cgroup/s.scope")),
            |_: &Path, _, _| {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "/sys/fs/cgroup/s.scope/cgroup.subtree_control: denied",
                ))
            },
        )
        .unwrap_err();
        assert!(refused.contains("/sys/fs/cgroup/s.scope"), "{refused}");
        assert!(refused.contains("cgroup.subtree_control"), "{refused}");
        // Were the cgroups made, this would be Ok.
        let lost = enter_leaves(
            MIB,
            || Err(io::Error::other("no cgroup")),
            |_: &Path, _, _| Ok(()),
        )
        .unwrap_err();
        assert!(lost.contains("no cgroup"), "{lost}");
    }
}
