//! A helper command a run asks something of (`systemctl`, `systemd-run`, `journalctl`, `ps`), run
//! to its end within a time limit, its stdout kept.

use std::io::Read;
use std::os::fd::AsFd;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, Signal};

/// The most stdout a helper may write; past it the helper is stopped and its answer is none, as
/// node's `execFile` did at its `maxBuffer`.
const STDOUT_MAX: usize = 1024 * 1024;
/// How often a helper that has closed its stdout is checked for its exit.
const EXIT_POLL: Duration = Duration::from_millis(5);

/// The time left before `deadline`, as `poll` takes it.
fn left(deadline: Instant) -> Option<Timespec> {
    let left = deadline.checked_duration_since(Instant::now())?;
    Timespec::try_from(left).ok()
}

/// `command`'s stdout, when it exits 0 within `limit`; none when it can't start, fails, writes
/// more than `STDOUT_MAX` or runs past `limit`, which then ends it.
///
/// # Errors
///
/// The chokepoint's, when it refuses to stop a helper past its limit: the helper may still run.
pub fn output(
    command: &str,
    args: &[String],
    limit: Duration,
) -> Result<Option<String>, bazhen_host_guard::Error> {
    Ok(answer(command, args, limit)?.ok())
}

/// `command`'s stdout, when it exits 0 within `limit`, or why there is none: it can't start, it
/// fails, it writes more than `STDOUT_MAX`, or it runs past `limit`, which then ends it.
///
/// # Errors
///
/// The chokepoint's, when it refuses to stop a helper past its limit: the helper may still run.
pub(crate) fn answer(
    command: &str,
    args: &[String],
    limit: Duration,
) -> Result<Result<String, String>, bazhen_host_guard::Error> {
    let deadline = Instant::now() + limit;
    let mut child = match Command::new(command)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => return Ok(Err(format!("{command} can't start: {e}"))),
    };
    let pid = Pid::from_child(&child);
    let kept = child.stdout.take().map_or_else(
        || Err(Cut::Unread("no pipe".to_owned())),
        |mut pipe| read_up_to(&mut pipe, deadline),
    );
    let why = match kept {
        Ok(kept) => loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(Ok(kept)),
                Ok(Some(status)) => return Ok(Err(format!("{command} failed: {status}"))),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(EXIT_POLL),
                Ok(None) => break Cut::Late,
                Err(e) => break Cut::Unread(e.to_string()),
            }
        },
        Err(cut) => cut,
    };
    kill_and_reap(&mut child, pid)?;
    Ok(Err(match why {
        Cut::Late => format!("{command} ran past {limit:?}"),
        Cut::Long => format!("{command} wrote more than {STDOUT_MAX} bytes"),
        Cut::Unread(e) => format!("{command}'s answer can't be read: {e}"),
    }))
}

/// Why a helper's stdout was cut short.
enum Cut {
    /// It didn't end by its deadline.
    Late,
    /// It passed `STDOUT_MAX`.
    Long,
    /// It couldn't be waited on: why.
    Unread(String),
}

/// What `pipe` holds up to its end, when it ends by `deadline` within `STDOUT_MAX` bytes; none
/// past either. It sends nothing: a caller that gets none stops the writer if it must.
pub(crate) fn read_within(pipe: &mut (impl Read + AsFd), deadline: Instant) -> Option<String> {
    read_up_to(pipe, deadline).ok()
}

/// What `pipe` holds up to its end, or why it was cut short: as `read_within`.
fn read_up_to(pipe: &mut (impl Read + AsFd), deadline: Instant) -> Result<String, Cut> {
    let mut kept = Vec::new();
    loop {
        let wait = left(deadline).ok_or(Cut::Late)?;
        let fd = pipe.as_fd();
        let mut fds = [PollFd::new(&fd, PollFlags::IN)];
        match poll(&mut fds, Some(&wait)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => continue,
            Ok(_) => {}
            Err(e) => return Err(Cut::Unread(e.to_string())),
        }
        let mut chunk = [0u8; 8192];
        match pipe.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                kept.extend_from_slice(chunk.get(..n).unwrap_or_default());
                if kept.len() > STDOUT_MAX {
                    return Err(Cut::Long);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    Ok(String::from_utf8_lossy(&kept).into_owned())
}

/// Kills `child`, `pid`, through the chokepoint, and reaps it: killed, or already exited.
fn kill_and_reap(child: &mut Child, pid: Pid) -> Result<(), bazhen_host_guard::Error> {
    bazhen_host_guard::signal_child(pid, Signal::KILL)?;
    let _ = child.wait();
    Ok(())
}

/// Waits up to `limit` for `child` to end, and kills one still running then; it is reaped either
/// way. Whether it had to be killed.
///
/// # Errors
///
/// When the chokepoint refuses to signal it.
pub(crate) fn reap_within(
    child: &mut Child,
    limit: Duration,
) -> Result<bool, bazhen_host_guard::Error> {
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return Ok(false),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(EXIT_POLL),
            _ => break,
        }
    }
    kill_and_reap(child, Pid::from_child(child))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Vec<String> {
        vec!["-c".to_owned(), script.to_owned()]
    }

    #[test]
    fn keeps_a_helpers_stdout_when_it_exits_0() {
        let got = output("/bin/sh", &sh("printf 'a\\nb'"), Duration::from_secs(10));
        assert_eq!(got.ok().flatten().as_deref(), Some("a\nb"));
    }

    #[test]
    fn answers_nothing_for_a_helper_that_fails_or_cant_start() {
        let failed = output("/bin/sh", &sh("echo x; exit 3"), Duration::from_secs(10));
        assert_eq!(failed.ok(), Some(None));
        let missing = output("/nonexistent/helper", &[], Duration::from_secs(10));
        assert_eq!(missing.ok(), Some(None));
    }

    #[test]
    fn says_whether_a_helper_couldnt_start_or_failed() {
        let failed = answer("/bin/sh", &sh("exit 3"), Duration::from_secs(10));
        let missing = answer("/nonexistent/helper", &[], Duration::from_secs(10));
        assert_eq!(
            (failed.ok(), missing.ok()),
            (
                Some(Err("/bin/sh failed: exit status: 3".to_owned())),
                Some(Err(format!(
                    "/nonexistent/helper can't start: {}",
                    std::io::Error::from(rustix::io::Errno::NOENT)
                )))
            )
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn ends_a_helper_past_its_limit_and_answers_nothing() {
        bazhen_test_signal::require_sandbox().unwrap();
        let started = Instant::now();
        let hung = answer(
            "/bin/sh",
            &sh("echo x; exec sleep 30"),
            Duration::from_millis(200),
        );
        assert_eq!(hung.ok(), Some(Err("/bin/sh ran past 200ms".to_owned())));
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
    }

    /// One that ends in time is only reaped; one that doesn't is killed, then reaped, at the limit.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn reaps_a_child_in_time_and_kills_one_past_its_limit() {
        bazhen_test_signal::require_sandbox().unwrap();
        let mut ends = Command::new("true").spawn().unwrap();
        let ended = reap_within(&mut ends, Duration::from_secs(10)).ok();
        let mut hangs = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = Pid::from_child(&hangs);
        let started = Instant::now();
        let killed = reap_within(&mut hangs, Duration::from_millis(100)).ok();
        let within = started.elapsed() < Duration::from_secs(10);
        // The kernel's own word, since a Child keeps the status it reaped.
        let unreaped = rustix::process::WaitIdOptions::EXITED
            | rustix::process::WaitIdOptions::NOHANG
            | rustix::process::WaitIdOptions::NOWAIT;
        let reaped = rustix::process::waitid(rustix::process::WaitId::Pid(pid), unreaped).is_err();
        assert_eq!(
            (ended, killed, within, reaped),
            (Some(false), Some(true), true, true)
        );
    }
}
