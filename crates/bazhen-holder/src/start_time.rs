//! When a process started, in epoch seconds, exactly as `ps -o lstart` shows it: the daemon
//! checks a pid against reuse by comparing the two, so the holder reads the same source `ps`
//! does on each OS. A child that has exited but isn't yet reaped still has one. The fields of a
//! `/proc/<pid>/stat` line are parsed in `bazhen_pid::stat`.

use std::io;

use bazhen_holder_proto::body::StartTime;
use rustix::process::Pid;
use thiserror::Error;

#[cfg(target_os = "macos")]
use crate::macos::start_micros as read_mark;
pub use bazhen_pid::stat::{
    has_exited, is_exiting, own_pid, parent_field, session_field, start_ticks, stat_field,
};

#[derive(Debug, Error)]
pub enum StartTimeError {
    #[error("no process {0}")]
    Absent(i32),
    #[error("could not read when process {pid} started: {source}")]
    Unreadable {
        pid: i32,
        #[source]
        source: io::Error,
    },
}

/// When `pid` started. Only for a pid the caller holds: its own, or a child it hasn't reaped yet,
/// an exited one included. Any other pid may be reused by another process at any time, so the
/// answer could be that one's.
///
/// # Errors
///
/// `Absent` when no process has the pid, a reaped child included; `Unreadable` when the OS won't
/// say, or says something this can't read.
pub fn of(pid: Pid) -> Result<StartTime, StartTimeError> {
    let raw = pid.as_raw_nonzero().get();
    let seconds = read(pid)?;
    StartTime::new(seconds).map_err(|e| StartTimeError::Unreadable {
        pid: raw,
        source: io::Error::other(e),
    })
}

/// When `pid` started, as the finest start the OS keeps, which no clock step moves: its mark. On
/// Linux, clock ticks since boot, which `of` adds to a boot time a clock step moves; on macOS,
/// epoch microseconds, as `epoch_micros` answers, the clock as it was read at fork. A process that
/// took the pid since has another, unless it started within the same tick or microsecond. As for
/// `of`, only for a pid the caller holds, or one whose mark it compares with one it read before.
///
/// # Errors
///
/// As `of`, except that on Linux a process that ends while its stat is read is `Unreadable`.
pub fn mark(pid: Pid) -> Result<u64, StartTimeError> {
    read_mark(pid)
}

#[cfg(target_os = "linux")]
fn read_mark(pid: Pid) -> Result<u64, StartTimeError> {
    let raw = pid.as_raw_nonzero().get();
    let unreadable = |source: io::Error| StartTimeError::Unreadable { pid: raw, source };
    let stat = std::fs::read(format!("/proc/{raw}/stat")).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            StartTimeError::Absent(raw)
        } else {
            unreadable(e)
        }
    })?;
    start_ticks(&stat).ok_or_else(|| unreadable(io::Error::other("an unreadable /proc stat file")))
}

/// When `pid` started, in microseconds since the epoch, as macOS keeps it, whose start in whole
/// seconds `of` answers. As for `of`, only for a pid the caller holds, or one whose start it
/// compares with a start it read before.
///
/// # Errors
///
/// As `of`.
#[cfg(target_os = "macos")]
pub fn epoch_micros(pid: Pid) -> Result<u64, StartTimeError> {
    crate::macos::start_micros(pid)
}

#[cfg(target_os = "linux")]
fn read(pid: Pid) -> Result<u64, StartTimeError> {
    let raw = pid.as_raw_nonzero().get();
    let unreadable = |source: io::Error| StartTimeError::Unreadable { pid: raw, source };
    // ESRCH: the process ended between the open and the read.
    let stat = std::fs::read(format!("/proc/{raw}/stat")).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ESRCH) {
            StartTimeError::Absent(raw)
        } else {
            unreadable(e)
        }
    })?;
    let system = std::fs::read("/proc/stat").map_err(unreadable)?;
    epoch_seconds(&system, &stat, rustix::param::clock_ticks_per_second())
        .ok_or_else(|| unreadable(io::Error::other("an unreadable /proc stat file")))
}

#[cfg(target_os = "macos")]
fn read(pid: Pid) -> Result<u64, StartTimeError> {
    crate::macos::start_seconds(pid)
}

/// What procps prints for `lstart`: the boot time plus the start in clock ticks since boot, in
/// whole seconds. `system` is `/proc/stat`, `stat` is `/proc/<pid>/stat`.
pub fn epoch_seconds(system: &[u8], stat: &[u8], ticks_per_second: u64) -> Option<u64> {
    let since_boot = start_ticks(stat)?.checked_div(ticks_per_second)?;
    boot_time(system)?.checked_add(since_boot)
}

/// The `btime` line of `/proc/stat`: when the system booted, in epoch seconds.
pub fn boot_time(system: &[u8]) -> Option<u64> {
    system
        .split(|&b| b == b'\n')
        .find_map(|line| line.strip_prefix(b"btime "))
        .and_then(|value| decimal(value.trim_ascii()))
}

fn decimal(digits: &[u8]) -> Option<u64> {
    std::str::from_utf8(digits).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use rustix::process::{WaitId, WaitIdOptions, waitid};

    use super::*;

    /// A `/proc/<pid>/stat` line for a program named `name`, started `ticks` after boot.
    fn stat_line(name: &[u8], ticks: u64) -> Vec<u8> {
        let mut line = b"4242 (".to_vec();
        line.extend_from_slice(name);
        line.extend_from_slice(b") S 1 4242 4242 0 -1 4194560 120 0 0 0 0 0 0 0 20 0 1 0 ");
        line.extend_from_slice(ticks.to_string().as_bytes());
        line.extend_from_slice(b" 2531328 166 18446744073709551615 0 0 0 0 0 0 0 0 0 0 0 0 17\n");
        line
    }

    const SYSTEM: &[u8] = b"cpu  1 2 3\nintr 9\nctxt 7\nbtime 1794630000\nprocesses 5\n";

    #[test]
    fn adds_the_whole_seconds_since_boot_to_the_boot_time() {
        let stat = stat_line(b"sh", 12_399);
        assert_eq!(epoch_seconds(SYSTEM, &stat, 100), Some(1_794_630_123));
    }

    #[test]
    fn reads_nothing_from_files_that_say_nothing() {
        let stat = stat_line(b"sh", 1);
        assert_eq!(epoch_seconds(b"cpu 1\n", &stat, 100), None);
        assert_eq!(epoch_seconds(SYSTEM, b"4242 (sh) S 1", 100), None);
        assert_eq!(epoch_seconds(SYSTEM, &stat, 0), None);
        assert_eq!(boot_time(b"btime -3\n"), None);
        assert_eq!(boot_time(b"btime \n"), None);
    }

    /// `ps -o lstart=` for `pid`, in UTC, as epoch seconds: `Sat Nov 14 18:14:57 2026`.
    fn ps_start(pid: u32) -> u64 {
        let out = Command::new("ps")
            .args(["-o", "lstart=", "-p", &pid.to_string()])
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let fields: Vec<&str> = text.split_whitespace().collect();
        let [_, month, day, time, year] = fields.as_slice() else {
            panic!("ps said {text:?}");
        };
        let months = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let month = i64::try_from(months.iter().position(|m| m == month).unwrap()).unwrap() + 1;
        let (year, day): (i64, i64) = (year.parse().unwrap(), day.parse().unwrap());
        let hms: Vec<i64> = time.split(':').map(|n| n.parse().unwrap()).collect();
        // Days from 1970-01-01 to the date (Howard Hinnant's days_from_civil).
        let y = if month <= 2 { year - 1 } else { year };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146_097 + doe - 719_468;
        u64::try_from(days * 86_400 + hms[0] * 3600 + hms[1] * 60 + hms[2]).unwrap()
    }

    fn pid_of(child: &std::process::Child) -> Pid {
        Pid::from_child(child)
    }

    /// pid 1 started at boot, long before this test, so an answer that isn't the pid's own shows.
    #[test]
    fn says_what_ps_says_of_a_process_started_long_ago() {
        let init = Pid::from_raw(1).unwrap();
        assert_eq!(of(init).unwrap().get(), ps_start(1));
    }

    #[test]
    fn says_what_ps_says_of_a_running_process() {
        let mut child = Command::new("sh")
            .args(["-c", "read _"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let ours = of(pid_of(&child)).unwrap().get();
        let theirs = ps_start(child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(ours, theirs);
    }

    /// The holder reads its child's start once the child may already have exited: a zombie
    /// still answers, and answers what it did while it ran.
    #[test]
    fn answers_for_a_child_that_has_exited_and_is_not_yet_reaped() {
        let mut child = Command::new("sh")
            .args(["-c", "read _"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = pid_of(&child);
        let running = of(pid).unwrap();
        drop(child.stdin.take());
        waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
        )
        .unwrap();
        let exited = of(pid).unwrap();
        child.wait().unwrap();
        assert_eq!(exited, running);
    }

    /// The microseconds are the start's own: a child started between two readings of the clock
    /// started between them, which its whole second alone wouldn't show.
    #[cfg(target_os = "macos")]
    #[test]
    fn says_in_microseconds_when_a_child_started_between_two_readings_of_the_clock() {
        let clock = || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
        };
        let before = u64::try_from(clock().as_micros()).unwrap();
        let mut child = Command::new("true").spawn().unwrap();
        let after = u64::try_from(clock().as_nanos().div_ceil(1000)).unwrap();
        let pid = pid_of(&child);
        let micros = epoch_micros(pid).unwrap();
        let seconds = of(pid).unwrap().get();
        child.wait().unwrap();
        assert!(
            (before..=after).contains(&micros),
            "{before} <= {micros} <= {after}"
        );
        assert_eq!(micros / 1_000_000, seconds);
    }

    #[test]
    fn a_reaped_child_is_absent() {
        let mut child = Command::new("true").spawn().unwrap();
        let pid = pid_of(&child);
        child.wait().unwrap();
        assert!(matches!(of(pid), Err(StartTimeError::Absent(_))));
        assert!(matches!(mark(pid), Err(StartTimeError::Absent(_))));
    }

    /// A process's mark is the kernel's own finest start, the same at every read: clock ticks
    /// since boot on Linux, epoch microseconds on macOS. pid 1 started long before the child, so
    /// a mark that isn't the pid's own shows.
    #[test]
    fn marks_a_process_by_the_finest_start_the_kernel_keeps() {
        let mut child = Command::new("sh")
            .args(["-c", "read _"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = pid_of(&child);
        let marked = mark(pid).unwrap();
        let again = mark(pid).unwrap();
        #[cfg(target_os = "linux")]
        let kernel = start_ticks(&std::fs::read(format!("/proc/{}/stat", child.id())).unwrap());
        #[cfg(target_os = "macos")]
        let kernel = epoch_micros(pid).ok();
        let init = mark(Pid::from_raw(1).unwrap()).unwrap();
        drop(child.stdin.take());
        child.wait().unwrap();
        assert_eq!((again, kernel), (marked, Some(marked)));
        assert!(init < marked, "{init} < {marked}");
    }
}
