//! Commands run in a process group of their own, which is ended whole once they outlive their
//! time.

use std::fs::File;
use std::io;
use std::pin::pin;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use futures_util::future::{Either, select};
use rustix::process::{Pid, Signal};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::process::{Child, Command};
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout, timeout_at};

use crate::{Error, Target, Unsafe, send, unreaped};

/// How long a killed group's leader is waited for before it is left to tokio to reap.
const REAP_GRACE: Duration = Duration::from_secs(1);
/// The deadline of a run whose limit is past what an `Instant` can hold.
const FAR: Duration = Duration::from_hours(100 * 365 * 24);

/// Has `command`'s child hold none of what this process was opening as it started, on macOS, where
/// that isn't sure otherwise (`bazhen_pid::keeps_only_its_own`). Linux opens and marks in one call,
/// and is left its faster start. Every child this process starts is given to this first.
pub(crate) fn apart(command: &mut Command) {
    if cfg!(target_os = "macos") {
        bazhen_pid::keeps_only_its_own(command.as_std_mut());
    }
}

/// A child leading a process group of its own. Its group is reached only through `signal`, and
/// only while the kernel says the child is unreaped: until then its pid is held, so no other group
/// can take the number. Dropped, as a run given up on is, it kills its group.
struct OwnGroup {
    child: Child,
    leader: Pid,
}

impl OwnGroup {
    fn spawn(command: &mut Command) -> io::Result<Self> {
        apart(command);
        let child = command.process_group(0).spawn()?;
        let leader = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .and_then(Pid::from_raw)
            .ok_or_else(|| io::Error::other("the started child has no pid"))?;
        Ok(Self { child, leader })
    }

    /// Whether the group was still there. A floor that couldn't read this process's ancestry, as
    /// when an ancestor exits mid-walk, is asked once more; its own group, unknown, stays so.
    fn signal(&self, signal: Signal) -> Result<bool, Error> {
        match self.signal_once(signal) {
            Err(Error::Unsafe {
                why: Unsafe::AncestryUnread,
                ..
            }) => self.signal_once(signal),
            sent => sent,
        }
    }

    fn signal_once(&self, signal: Signal) -> Result<bool, Error> {
        if self.child.id().is_none() || !unreaped(self.leader) {
            return Err(Error::Unsafe {
                target: Target::Group(self.leader),
                why: Unsafe::Reaped,
            });
        }
        send(self.leader, signal)
    }

    /// Kills the group, then reaps its leader if it goes within `REAP_GRACE`.
    async fn end(&mut self) -> Result<(), Error> {
        self.signal(Signal::KILL)?;
        // A leader not reaped in time is reaped by tokio once its child is dropped.
        let _ = timeout(REAP_GRACE, self.child.wait()).await;
        Ok(())
    }
}

impl Drop for OwnGroup {
    fn drop(&mut self) {
        // Refused for a leader already reaped, which is every run that ended.
        let _ = self.signal(Signal::KILL);
    }
}

/// How a bounded run ended.
#[derive(Debug)]
pub enum Ended {
    /// It exited, or a signal from elsewhere ended it.
    Exited(ExitStatus),
    /// It outlived its time, and its group was killed.
    TimedOut,
    /// It couldn't be started: most often, there is no such command.
    Unstarted(io::Error),
    /// It was started but couldn't be waited for: something else reaped it, so its group, whose
    /// number may now be another's, was left alone.
    Unwaited(io::Error),
}

/// The most bytes of each of a kept run's stdout and stderr that are kept; the rest is read and
/// dropped.
pub const OUTPUT_MAX: usize = 64 * 1024;

/// A kept run: how it ended, and the first bytes of each of its stdout and stderr, up to its cap.
#[derive(Debug)]
pub struct Ran {
    pub ended: Ended,
    /// Whether its stdout ran past the cap, so what is kept isn't all of it.
    pub cut: bool,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

impl Ran {
    /// What it kept of its stdout, as it came.
    #[must_use]
    pub fn stdout(&self) -> &[u8] {
        &self.stdout
    }

    /// What it kept of its stdout and stderr, as text: each run of bytes that isn't UTF-8, as a cap
    /// that cut a character leaves one, read as U+FFFD.
    #[must_use]
    pub fn text(&self) -> (String, String) {
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        (text(&self.stdout), text(&self.stderr))
    }
}

/// Runs `command` with no stdin, in a process group of its own, and kills that group if the run
/// hasn't ended by `limit`: the command, its output closed, and its exit. Its output is read and
/// dropped, so a member of its group that holds the output open is still within the limit. The
/// command's program, arguments and environment are its caller's; nothing is run through a shell
/// unless the caller names one. A member that closes its output and outlives its leader's exit is
/// left running, as in TypeScript: once its leader is reaped, the group's number is free.
///
/// # Errors
///
/// Only when the group of a run past its limit couldn't be killed: the floor refused it, twice
/// where it couldn't read this process's ancestry, or the kill failed. The group is then left running. How the command itself ended is
/// never an error.
pub async fn run_bounded(command: Command, limit: Duration) -> Result<Ended, Error> {
    Ok(run(command, limit, 0, Stdio::null(), &[]).await?.ended)
}

/// `run_bounded`, keeping the first `OUTPUT_MAX` bytes of the command's stdout and stderr.
///
/// # Errors
///
/// `run_bounded`'s.
pub async fn run_kept(command: Command, limit: Duration) -> Result<Ran, Error> {
    run(command, limit, OUTPUT_MAX, Stdio::null(), &[]).await
}

/// `run_kept`, with `held` as the command's stdin: a lock on it lasts as long as the command does,
/// though this process ends first.
///
/// # Errors
///
/// `run_bounded`'s.
pub async fn run_holding(command: Command, held: File, limit: Duration) -> Result<Ran, Error> {
    run(command, limit, OUTPUT_MAX, held.into(), &[]).await
}

/// `run_kept`, with `input` and then its end on the command's stdin, keeping the first `keep`
/// bytes of each of its stdout and stderr. The input is written while the output is read, so
/// neither holds up the other, and a command that ends without reading it all is no failure.
///
/// # Errors
///
/// `run_bounded`'s.
pub async fn run_fed(
    command: Command,
    input: &[u8],
    keep: usize,
    limit: Duration,
) -> Result<Ran, Error> {
    run(command, limit, keep, Stdio::piped(), input).await
}

/// `run_fed` with no input, for a command whose answer is whole once `answered` says so of what it
/// kept of stdout, given anew each time more came. From then on the run ends as the command exits,
/// though a program it left in the background holds the output open: that program is left running,
/// as a terminal leaves it. The output is read until then, so the command isn't held up by it.
///
/// # Errors
///
/// `run_bounded`'s.
pub async fn run_answering(
    command: Command,
    keep: usize,
    limit: Duration,
    answered: impl FnMut(&[u8]) -> bool,
) -> Result<Ran, Error> {
    run_until(command, limit, keep, Stdio::piped(), &[], answered).await
}

async fn run(
    command: Command,
    limit: Duration,
    keep: usize,
    stdin: Stdio,
    input: &[u8],
) -> Result<Ran, Error> {
    run_until(command, limit, keep, stdin, input, |_| false).await
}

async fn run_until(
    mut command: Command,
    limit: Duration,
    keep: usize,
    stdin: Stdio,
    input: &[u8],
    mut answered: impl FnMut(&[u8]) -> bool,
) -> Result<Ran, Error> {
    command
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let start = Instant::now();
    let deadline = start.checked_add(limit).unwrap_or(start + FAR);
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut group = match OwnGroup::spawn(&mut command) {
        Ok(group) => group,
        Err(e) => {
            return Ok(Ran {
                ended: Ended::Unstarted(e),
                cut: false,
                stdout,
                stderr,
            });
        }
    };
    let fed = feed(group.child.stdin.take(), input);
    let out = group.child.stdout.take();
    let err = group.child.stderr.take();
    // Short of an answer, the output is read to its end before the leader is waited for, so a
    // leader that has exited while a member of its group still holds the output is still unreaped
    // when the deadline kills that group.
    let mut cut = false;
    let (say, said) = oneshot::channel();
    let mut say = Some(say);
    let read = futures_util::future::join3(
        fed,
        async {
            cut = read_out(out, &mut stdout, keep, |kept| {
                if say.is_some() && answered(kept) {
                    let _ = say.take().map(|say| say.send(()));
                }
            })
            .await;
            // Its output closed, there is no more to answer.
            drop(say.take());
        },
        read_out(err, &mut stderr, keep, |_| ()),
    );
    let exited = async {
        if said.await.is_ok() {
            group.child.wait().await
        } else {
            std::future::pending().await
        }
    };
    let first = {
        let (read, exited) = (pin!(read), pin!(exited));
        timeout_at(deadline, select(read, exited))
            .await
            .map(|first| match first {
                Either::Left(_) => None,
                Either::Right((status, _)) => Some(status),
            })
    };
    let status = match first {
        Ok(None) => timeout_at(deadline, group.child.wait()).await,
        Ok(Some(status)) => Ok(status),
        Err(late) => Err(late),
    };
    let ended = match status {
        Ok(Ok(status)) => Ended::Exited(status),
        Ok(Err(e)) => Ended::Unwaited(e),
        Err(_) => {
            group.end().await?;
            Ended::TimedOut
        }
    };
    Ok(Ran {
        ended,
        cut,
        stdout,
        stderr,
    })
}

/// Writes `input` to `pipe`, then closes it. A write that fails, as when the command has ended,
/// ends it.
async fn feed(pipe: Option<impl AsyncWrite + Unpin>, input: &[u8]) {
    if let Some(mut pipe) = pipe {
        let _ = pipe.write_all(input).await;
    }
}

/// Reads `pipe` to its end, keeping its first `keep` bytes in `into`, shown to `more` after each
/// read, and dropping the rest: whether any were dropped. A read that fails ends it.
async fn read_out(
    pipe: Option<impl AsyncRead + Unpin>,
    into: &mut Vec<u8>,
    keep: usize,
    mut more: impl FnMut(&[u8]),
) -> bool {
    let Some(mut pipe) = pipe else { return false };
    let mut chunk = vec![0; 8192];
    let mut cut = false;
    while let Ok(n @ 1..) = pipe.read(&mut chunk).await {
        let room = keep.saturating_sub(into.len());
        cut |= n > room;
        into.extend_from_slice(chunk.get(..n.min(room)).unwrap_or_default());
        more(into);
    }
    cut
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use rustix::process::{Pid, Signal, WaitOptions};
    use tokio::process::Command;

    use super::{
        Ended, OUTPUT_MAX, OwnGroup, Ran, run_answering, run_bounded, run_fed, run_holding,
        run_kept,
    };
    use crate::{Error, Target, Unsafe, children_kept, keep_exited_children};

    fn block_on<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    fn ran(command: Command, limit: Duration) -> Ended {
        block_on(run_bounded(command, limit)).unwrap()
    }

    /// Where a test's script writes the pid of a process it starts, named for the test.
    fn pid_file(test: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "bazhen-host-guard-{test}-{}",
            rustix::process::getpid().as_raw_pid()
        ));
        let _ = std::fs::remove_file(&path);
        path
    }

    fn pid_in(path: &Path) -> Pid {
        let line = std::fs::read_to_string(path).unwrap();
        std::fs::remove_file(path).unwrap();
        Pid::from_raw(line.trim().parse().unwrap()).unwrap()
    }

    /// Whether `pid` has ended: no process, or one exited and not yet reaped by whoever its
    /// parent now is, as `ps` reads it on Linux and macOS alike. A `ps` that can't run fails the
    /// test, rather than read as an end.
    fn ended(pid: Pid) -> bool {
        let out = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.as_raw_pid().to_string()])
            .output()
            .unwrap();
        let state = String::from_utf8(out.stdout).unwrap();
        let state = state.trim();
        assert!(out.status.success() || state.is_empty(), "ps: {state}");
        state.is_empty() || state.starts_with('Z')
    }

    /// Whether `pid` ends within a few seconds: the kernel delivers a group's SIGKILL at once, but
    /// the process is gone only once it is reaped.
    fn ends_soon(pid: Pid) -> bool {
        for _ in 0..100 {
            if ended(pid) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn answers_how_a_run_that_ends_in_time_exited() {
        bazhen_test_signal::require_sandbox().unwrap();
        let run = ran(
            sh("echo out; echo err >&2; exit 3"),
            Duration::from_secs(10),
        );
        let Ended::Exited(status) = run else {
            panic!("{run:?}")
        };
        assert_eq!(status.code(), Some(3));
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn keeps_the_output_of_a_kept_run() {
        bazhen_test_signal::require_sandbox().unwrap();
        let run = block_on(run_kept(
            sh("echo out; echo err >&2; exit 3"),
            Duration::from_secs(10),
        ))
        .unwrap();
        assert!(
            matches!(&run.ended, Ended::Exited(s) if s.code() == Some(3)),
            "{run:?}"
        );
        assert_eq!(run.stdout, b"out\n");
        assert_eq!(run.stderr, b"err\n");
    }

    #[test]
    fn reads_what_a_run_kept_as_text_each_stream_its_own_and_bytes_not_utf8_replaced() {
        let ran = Ran {
            ended: Ended::TimedOut,
            cut: false,
            stdout: b"out \xe2\x82".to_vec(),
            stderr: "err \u{20ac}".into(),
        };
        assert_eq!(
            ran.text(),
            ("out \u{fffd}".to_owned(), "err \u{20ac}".to_owned())
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn feeds_a_run_its_input_and_the_end_of_it_while_reading_what_it_prints() {
        bazhen_test_signal::require_sandbox().unwrap();
        // More than a pipe holds each way, so writing it all before reading any would hang.
        let input = vec![b'x'; 1_000_000];
        let run = block_on(run_fed(
            sh("cat"),
            &input,
            input.len(),
            Duration::from_secs(10),
        ))
        .unwrap();
        assert!(
            matches!(&run.ended, Ended::Exited(s) if s.success()),
            "{:?}",
            run.ended
        );
        assert!(run.stdout == input && !run.cut);
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn gives_a_run_the_very_file_it_is_to_hold() {
        bazhen_test_signal::require_sandbox().unwrap();
        let path = std::env::temp_dir().join(format!("bazhen-held-{}", std::process::id()));
        std::fs::write(&path, "held").unwrap();
        let held = std::fs::File::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let run = block_on(run_holding(sh("cat"), held, Duration::from_secs(10))).unwrap();
        assert_eq!(run.stdout, b"held", "{:?}", run.ended);
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn says_a_run_was_cut_once_it_prints_past_its_cap_and_not_at_it() {
        bazhen_test_signal::require_sandbox().unwrap();
        let cut = |keep| {
            let run = block_on(run_fed(
                sh("printf four"),
                b"",
                keep,
                Duration::from_secs(10),
            ));
            run.unwrap().cut
        };
        assert_eq!((cut(3), cut(4)), (true, false));
    }

    /// Past the cap the output is still read, so the command isn't held up writing it.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn keeps_no_more_output_than_its_cap_and_reads_the_rest() {
        bazhen_test_signal::require_sandbox().unwrap();
        let run = block_on(run_kept(
            sh("head -c 1000000 /dev/zero; echo done >&2"),
            Duration::from_secs(10),
        ))
        .unwrap();
        assert!(
            matches!(&run.ended, Ended::Exited(s) if s.success()),
            "{run:?}"
        );
        assert_eq!(run.stdout.len(), OUTPUT_MAX);
        assert_eq!(run.stderr, b"done\n");
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn answers_a_command_that_isnt_there_as_unstarted() {
        bazhen_test_signal::require_sandbox().unwrap();
        let run = ran(
            Command::new("/nonexistent/bazhen-no-such-command"),
            Duration::from_secs(10),
        );
        assert!(
            matches!(&run, Ended::Unstarted(e) if e.kind() == ErrorKind::NotFound),
            "{run:?}"
        );
    }

    /// The pipe is open to children, as macOS has it between its opening and its marking. Left to
    /// this child, whoever reads that pipe would wait for as long as the child runs.
    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn starts_a_run_that_holds_no_pipe_another_was_opening() {
        bazhen_test_signal::require_sandbox().unwrap();
        let (ours, theirs) = std::io::pipe().unwrap();
        rustix::io::fcntl_setfd(&theirs, rustix::io::FdFlags::empty()).unwrap();
        block_on(async {
            let _long = OwnGroup::spawn(&mut sh("exec sleep 30")).unwrap();
            drop(theirs);
            assert!(crate::tests::ends_soon(ours));
        });
    }

    /// Its output closed, the run is past reading and waits for its leader; a grandchild in its
    /// group, which a kill of the leader alone would leave running, ends with the group.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn kills_the_whole_group_of_a_run_that_outlives_its_time() {
        bazhen_test_signal::require_sandbox().unwrap();
        let file = pid_file("outlives");
        let script = format!(
            "sleep 30 >/dev/null 2>&1 & echo $! > '{}'; exec >&- 2>&-; wait",
            file.display()
        );
        let run = ran(sh(&script), Duration::from_secs(2));
        assert!(matches!(run, Ended::TimedOut), "{run:?}");
        assert!(ends_soon(pid_in(&file)));
    }

    /// The leader exits at once, but a member of its group holds the output open: the run is
    /// still bounded, and the member still ends with its group.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn kills_a_member_that_holds_the_output_after_its_leader_exits() {
        bazhen_test_signal::require_sandbox().unwrap();
        let file = pid_file("holds");
        let script = format!("sleep 30 & echo $! > '{}'", file.display());
        let run = ran(sh(&script), Duration::from_secs(2));
        assert!(matches!(run, Ended::TimedOut), "{run:?}");
        assert!(ends_soon(pid_in(&file)));
    }

    /// Its answer whole and its leader gone, a run ends at once, and the member that holds the
    /// output is left running: it still writes its file afterwards.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn ends_with_an_answered_run_s_leader_and_leaves_a_member_that_holds_the_output() {
        bazhen_test_signal::require_sandbox().unwrap();
        let file = pid_file("answered");
        let script = format!(
            "(sleep 3; echo lived > '{}') & printf answer",
            file.display()
        );
        let run = block_on(run_answering(
            sh(&script),
            64,
            Duration::from_secs(60),
            |out| out.ends_with(b"answer"),
        ))
        .unwrap();
        let before = file.exists();
        for _ in 0..100 {
            if file.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let lived = file.exists();
        let _ = std::fs::remove_file(&file);
        assert!(
            matches!(&run.ended, Ended::Exited(s) if s.success()),
            "{run:?}"
        );
        assert_eq!((run.stdout(), before, lived), (&b"answer"[..], false, true));
    }

    /// An answer is no licence to run on: the leader is held to the limit, and its group ends.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn kills_the_group_of_an_answered_run_whose_leader_outlives_its_time() {
        bazhen_test_signal::require_sandbox().unwrap();
        let file = pid_file("answered-late");
        let script = format!(
            "sleep 30 & echo $! > '{}'; printf answer; wait",
            file.display()
        );
        let run = block_on(run_answering(
            sh(&script),
            64,
            Duration::from_secs(2),
            |_| true,
        ))
        .unwrap();
        assert!(matches!(run.ended, Ended::TimedOut), "{run:?}");
        assert_eq!(run.stdout(), b"answer");
        assert!(ends_soon(pid_in(&file)));
    }

    /// Started by a parent that ignored SIGCHLD, as a daemon can be, the kernel would reap the
    /// leader itself; given its default first, the leader is held, and its group still reached.
    /// The test runs itself again under such a parent.
    /// On macOS the leader is held anyway, so only Linux's run shows the default is what holds
    /// it. The run inherits its ignore across perl's exec, which clears the flag that kernel
    /// reaps by, and tokio's first spawn then sets a SIGCHLD handler of its own.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn kills_a_member_after_its_leader_exits_once_an_ignored_sigchld_is_given_its_default() {
        bazhen_test_signal::require_sandbox().unwrap();
        if !bazhen_test_signal::in_sigchld_ignored_run() {
            bazhen_test_signal::rerun_with_sigchld_ignored(
                "group::tests::kills_a_member_after_its_leader_exits_once_an_ignored_sigchld_is_given_its_default",
                true,
            )
            .unwrap();
            return;
        }
        assert!(!children_kept().unwrap(), "the run left SIGCHLD kept");
        keep_exited_children().unwrap();
        let file = pid_file("kept");
        let script = format!("sleep 30 & echo $! > '{}'", file.display());
        let run = ran(sh(&script), Duration::from_secs(2));
        assert!(matches!(run, Ended::TimedOut), "{run:?}");
        assert!(ends_soon(pid_in(&file)));
    }

    /// The control: left ignored, the kernel reaps the leader as it exits, and its group, whose
    /// number may be another's, is refused. The member ends by itself soon after. Linux's alone:
    /// tokio waits on a child there through a pidfd, and leaves SIGCHLD ignored. On macOS the
    /// kernel keeps the leader, since an ignore inherited across exec reaps no child there, and
    /// tokio's first spawn sets a handler of its own besides, with no `SA_NOCLDWAIT`. The test
    /// runs itself again under a parent that ignored SIGCHLD.
    #[test]
    #[cfg(target_os = "linux")]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_the_group_of_a_leader_the_kernel_reaped_as_sigchld_was_ignored() {
        bazhen_test_signal::require_sandbox().unwrap();
        if !bazhen_test_signal::in_sigchld_ignored_run() {
            bazhen_test_signal::rerun_with_sigchld_ignored(
                "group::tests::refuses_the_group_of_a_leader_the_kernel_reaped_as_sigchld_was_ignored",
                true,
            )
            .unwrap();
            return;
        }
        assert!(!children_kept().unwrap(), "the run left SIGCHLD kept");
        let run = block_on(run_bounded(sh("sleep 3 &"), Duration::from_secs(1)));
        assert!(
            matches!(
                run,
                Err(Error::Unsafe {
                    target: Target::Group(_),
                    why: Unsafe::Reaped,
                })
            ),
            "{run:?}"
        );
    }

    /// A run given up on, as a handler's future dropped when its client goes, still ends its
    /// group.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn kills_the_group_of_a_run_given_up_on() {
        bazhen_test_signal::require_sandbox().unwrap();
        let file = pid_file("dropped");
        let script = format!(
            "sleep 30 >/dev/null 2>&1 & echo $! > '{}'; exec >&- 2>&-; wait",
            file.display()
        );
        block_on(async {
            let run = run_bounded(sh(&script), Duration::from_secs(600));
            assert!(
                tokio::time::timeout(Duration::from_secs(2), run)
                    .await
                    .is_err()
            );
        });
        assert!(ends_soon(pid_in(&file)));
    }

    /// Reaped by something other than its `Child`, which still names its pid, the leader's pid is
    /// free: the kernel is asked, not the `Child`.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn sends_nothing_to_a_group_whose_leader_something_else_reaped() {
        bazhen_test_signal::require_sandbox().unwrap();
        block_on(async {
            let group = OwnGroup::spawn(&mut Command::new("true")).unwrap();
            rustix::process::waitpid(Some(group.leader), WaitOptions::empty()).unwrap();
            assert!(group.child.id().is_some());
            assert_eq!(
                group.signal(Signal::KILL),
                Err(Error::Unsafe {
                    target: Target::Group(group.leader),
                    why: Unsafe::Reaped,
                })
            );
        });
    }

    /// Reaped, the leader's pid is free, and the group's number can become another's.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn sends_nothing_to_a_group_whose_leader_has_been_reaped() {
        bazhen_test_signal::require_sandbox().unwrap();
        block_on(async {
            let mut group = OwnGroup::spawn(&mut Command::new("true")).unwrap();
            group.child.wait().await.unwrap();
            assert_eq!(
                group.signal(Signal::KILL),
                Err(Error::Unsafe {
                    target: Target::Group(group.leader),
                    why: Unsafe::Reaped,
                })
            );
        });
    }
}
