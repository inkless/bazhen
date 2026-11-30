//! The argv that starts a test binary its runner caps, where systemd can't.

use crate::args::Cap;

const GIB: u64 = 1024 * 1024 * 1024;
const CPU_SCRIPT: &str = r#"ulimit -S -t "$1" && ulimit -H -t "$2" && shift 2"#;

/// The CPU time, in seconds, a test binary may use while no runner watches it. The kernel counts
/// CPU summed over every thread, so the wall-clock time cap is multiplied by the cores a test could
/// use: the runner's timer is the real time cap, and this only ends a test whose runner has died.
#[must_use]
pub fn cpu_limit(cap: Cap, cores: u64) -> u64 {
    (cap.time.as_secs() + u64::from(cap.time.subsec_nanos() > 0)).saturating_mul(cores)
}

/// The argv that starts a test binary under limits that hold it even if its runner is killed and
/// leaves it unwatched:
/// - a CPU-time limit, everywhere, its soft limit 10 s below its hard one, so the test gets
///   SIGXCPU, which says why, before the kernel's SIGKILL;
/// - on Linux, a data limit (`RLIMIT_DATA` counts anonymous mappings), a quarter above the cap, so
///   the watchdog's kill comes first and says why, and never below 2 GiB, since a runtime's own
///   reservations under a smaller one (V8's) would stop it starting;
/// - on Linux where util-linux's `setpriv` can, SIGKILL when its runner dies. The signal is set
///   after the fork, so a runner that dies in that moment still leaves its test running.
///
/// darwin has no data limit that counts mappings and no parent-death signal, so a test whose runner
/// was killed there is bounded by its CPU time alone.
#[must_use]
pub fn owned_argv(
    command: &str,
    args: &[String],
    cap: Cap,
    linux: bool,
    setpriv: Option<&str>,
    cores: u64,
) -> (String, Vec<String>) {
    let cpu = cpu_limit(cap, cores);
    let cpu_args = [cpu.to_string(), cpu.saturating_add(10).to_string()];
    let tail = cpu_args
        .into_iter()
        .chain([command.to_owned()])
        .chain(args.iter().cloned());
    if !linux {
        let script = format!(r#"{CPU_SCRIPT} && exec "$@""#);
        let line = ["-c".to_owned(), script, "sh".to_owned()]
            .into_iter()
            .chain(tail)
            .collect();
        return ("sh".to_owned(), line);
    }
    let data_bytes = cap.memory.saturating_add(cap.memory / 4).max(2 * GIB);
    let data = data_bytes.div_ceil(1024).to_string();
    let script = format!(r#"ulimit -d "$1" && shift && {CPU_SCRIPT} && exec "$@""#);
    let limited = ["-c".to_owned(), script, "sh".to_owned(), data]
        .into_iter()
        .chain(tail);
    match setpriv {
        None => ("sh".to_owned(), limited.collect()),
        Some(path) => {
            let head = ["--pdeathsig", "KILL", "--", "sh"].map(str::to_owned);
            (path.to_owned(), head.into_iter().chain(limited).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const FOUR: Cap = Cap {
        memory: 4 * GIB,
        time: Duration::from_mins(15),
    };

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn on_linux_starts_under_a_data_limit_a_quarter_above_its_cap_and_a_cpu_time_limit() {
        let script = format!(r#"ulimit -d "$1" && shift && {CPU_SCRIPT} && exec "$@""#);
        let want = words(&[
            "-c",
            &script,
            "sh",
            &(5 * 1024 * 1024).to_string(),
            "7200",
            "7210",
            "/t/a",
            "--x",
        ]);
        assert_eq!(
            owned_argv("/t/a", &words(&["--x"]), FOUR, true, None, 8),
            ("sh".to_owned(), want)
        );
    }

    #[test]
    fn may_use_its_time_caps_cpu_on_every_core() {
        assert_eq!(cpu_limit(FOUR, 8), 15 * 60 * 8);
    }

    #[test]
    fn dies_with_its_runner_on_linux_where_setpriv_can_say_so() {
        let (bin, argv) = owned_argv("/t/a", &[], FOUR, true, Some("/usr/bin/setpriv"), 8);
        assert_eq!(bin, "/usr/bin/setpriv");
        assert_eq!(
            argv.get(..5),
            Some(words(&["--pdeathsig", "KILL", "--", "sh", "-c"]).as_slice())
        );
    }

    #[test]
    fn never_gets_a_data_limit_below_2_gib() {
        let small = Cap {
            memory: 128 * 1024 * 1024,
            ..FOUR
        };
        let (_, argv) = owned_argv("/t/a", &[], small, true, None, 8);
        assert_eq!(argv.get(3), Some(&(2 * 1024 * 1024).to_string()));
    }

    #[test]
    fn on_darwin_starts_under_its_cpu_time_alone() {
        let script = format!(r#"{CPU_SCRIPT} && exec "$@""#);
        let want = words(&["-c", &script, "sh", "7200", "7210", "/t/a", "--x"]);
        assert_eq!(
            owned_argv("/t/a", &words(&["--x"]), FOUR, false, None, 8),
            ("sh".to_owned(), want)
        );
    }
}
