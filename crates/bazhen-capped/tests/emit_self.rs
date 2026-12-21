//! `capped --emit-self`: the run hands over the very binary it runs, which falsify copies from
//! `/proc/<pid>/exe` and pins. Ready is its stdout closing while it still runs; it ends once its
//! stdin closes. It runs nothing and signals nothing, so these run anywhere.
#![cfg(target_os = "linux")]

use std::error::Error;
use std::fs;
use std::io::Read as _;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use bazhen_rails::EMIT_SELF_FLAG;
use rustix::event::{PollFd, PollFlags, Timespec, poll};

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

const BOUND: Duration = Duration::from_secs(30);

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_bazhen-capped"))
}

fn emitting(program: &Path, stdin: Stdio) -> Result<Child> {
    Ok(Command::new(program)
        .arg(EMIT_SELF_FLAG)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?)
}

/// Whether every writer of `fd` let go of it within `bound`.
fn hung_up_within(fd: impl AsFd, bound: Duration) -> Result<bool> {
    let timeout = Timespec::try_from(bound)?;
    let mut fds = [PollFd::new(&fd, PollFlags::IN)];
    poll(&mut fds, Some(&timeout))?;
    Ok(fds[0].revents().contains(PollFlags::HUP))
}

/// The child's exit code once it ends within `bound`; `None` if it doesn't, or a signal ended it.
fn code_within(child: &mut Child, bound: Duration) -> Result<Option<i32>> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.code());
        }
        if start.elapsed() > bound {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        // A scratch folder left behind is only clutter in /tmp.
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn closes_its_stdout_while_it_runs_its_own_binary_and_ends_once_its_stdin_closes() {
    let mut child = emitting(exe(), Stdio::piped()).unwrap();
    let mut out = child.stdout.take().unwrap();
    let hung_up = hung_up_within(&out, BOUND).unwrap();
    let mut said = Vec::new();
    out.read_to_end(&mut said).unwrap();
    let running = child.try_wait().unwrap().is_none();
    let image = fs::read(format!("/proc/{}/exe", child.id())).unwrap_or_default();
    let its_own = image == fs::read(exe()).unwrap();
    drop(child.stdin.take());
    let code = code_within(&mut child, BOUND).unwrap();
    assert_eq!(
        (hung_up, said, running, its_own, code),
        (true, Vec::new(), true, true, Some(0))
    );
}

#[test]
fn refuses_a_stdin_that_is_no_pipe_rather_than_wait_on_it() {
    let mut child = emitting(exe(), Stdio::null()).unwrap();
    let code = code_within(&mut child, BOUND).unwrap();
    let mut err = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains(EMIT_SELF_FLAG), "{err}");
}

#[test]
fn names_itself_bazhen_capped_whatever_name_it_was_started_by() {
    let dir = Scratch(std::env::temp_dir().join(format!("bz-capped-name-{}", std::process::id())));
    fs::create_dir_all(&dir.0).unwrap();
    let other = dir.0.join("not-capped");
    std::os::unix::fs::symlink(exe(), &other).unwrap();
    let mut child = emitting(&other, Stdio::piped()).unwrap();
    let out = child.stdout.take().unwrap();
    let hung_up = hung_up_within(&out, BOUND).unwrap();
    let name = fs::read_to_string(format!("/proc/{}/comm", child.id())).unwrap_or_default();
    drop(child.stdin.take());
    let code = code_within(&mut child, BOUND).unwrap();
    assert_eq!(
        (hung_up, name.as_str(), code),
        (true, "bazhen-capped\n", Some(0))
    );
}
