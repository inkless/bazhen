//! The processes that run, found by what they run, as Linux shows them.
//!
//! A child shows its parent's command line, environment and program until it begins one of its own,
//! so a look at that moment finds two where one runs. The kernel marks such a child, and it is left
//! out here. A process that is gone is no process, but one that is there and can't be read is an
//! error: a test that waits until none is left would take it for the last one's end.
//!
//! For a moment of its exec a process belongs to root, when only root may read it, and its
//! environment is empty or cut short. So what is refused or cut is looked at again, for a short time.

use std::io;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use bazhen_pid::stat::{has_ended, stat_field};
use rustix::io::Errno;

/// Longer than a process takes for its exec.
const WITHIN: Duration = Duration::from_secs(1);

/// How long after one look at a process the next is made.
const APART: Duration = Duration::from_millis(5);

/// The kernel's `PF_FORKNOEXEC`, in field 9 of a `/proc/<pid>/stat` line: a process that was forked
/// and has begun no program since.
const NOT_BEGUN: u64 = 0x40;

/// What `read` gave of a process: `None` where the process is gone.
fn there<T>(read: io::Result<T>) -> io::Result<Option<T>> {
    match read {
        Ok(read) => Ok(Some(read)),
        Err(err)
            if err.kind() == io::ErrorKind::NotFound
                || err.raw_os_error() == Some(Errno::SRCH.raw_os_error()) =>
        {
            Ok(None)
        }
        Err(err) => Err(err),
    }
}

fn read(pid: u32, file: &str) -> io::Result<Option<Vec<u8>>> {
    there(std::fs::read(format!("/proc/{pid}/{file}")))
        .map_err(|err| io::Error::new(err.kind(), format!("the {file} of {pid}: {err}")))
}

/// What `look` gives of a process, looked again within `within` while it is refused or cut short, as
/// in the middle of an exec. It is the whole look that is made again, as the process may be another
/// program by then.
fn settled<T>(within: Duration, mut look: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let started = Instant::now();
    loop {
        match look() {
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::PermissionDenied | io::ErrorKind::UnexpectedEof
                ) && started.elapsed() <= within =>
            {
                thread::sleep(APART);
            }
            looked => return looked,
        }
    }
}

/// Whether `bytes`, a list whose entries each end in a NUL, has `word`.
fn has(bytes: &[u8], word: &str) -> bool {
    bytes.split(|b| *b == 0).any(|w| w == word.as_bytes())
}

/// Every process there is, by pid.
///
/// # Errors
///
/// Where `/proc` can't be listed.
pub fn all() -> io::Result<Vec<u32>> {
    let mut pids = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        pids.extend(
            entry?
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok()),
        );
    }
    pids.sort_unstable();
    Ok(pids)
}

/// Whether `pid` has begun a program of its own. Asked before anything else is read of it: what is
/// read after a yes is the process's own, and what was read before may be its parent's. A process
/// that forks on purpose and goes on without a program never has, and one that has ended runs none.
///
/// # Errors
///
/// Where the process is there and its state can't be read.
pub fn begun(pid: u32) -> io::Result<bool> {
    let Some(stat) = read(pid, "stat")? else {
        return Ok(false);
    };
    let flags = stat_field(&stat, 9)
        .and_then(|field| std::str::from_utf8(field).ok()?.parse::<u64>().ok())
        .ok_or_else(|| io::Error::other(format!("no flags in the stat of {pid}")))?;
    Ok(flags & NOT_BEGUN == 0 && !has_ended(&stat))
}

/// The processes whose command line, word by word, `is` holds for, with each of `vars`, a
/// `NAME=VALUE`, in their environment.
///
/// # Errors
///
/// Where one with such a command line is there and its environment can't be read, or none can be
/// looked at.
pub fn running(vars: &[&str], is: impl Fn(&[&[u8]]) -> bool) -> io::Result<Vec<u32>> {
    let mut found = Vec::new();
    for pid in all()? {
        // Anyone may read a command line, but an environment only its own user, so that is asked
        // of those alone that have the words.
        let one = settled(WITHIN, || {
            Ok(begun(pid)?
                && read(pid, "cmdline")?
                    .is_some_and(|line| is(&line.split(|b| *b == 0).collect::<Vec<_>>()))
                && environ_has(pid, vars)?)
        })?;
        if one {
            found.push(pid);
        }
    }
    Ok(found)
}

/// Whether a command line has each of `words`, for [`running`].
pub fn with(words: &[&str]) -> impl Fn(&[&[u8]]) -> bool {
    move |line| words.iter().all(|word| line.contains(&word.as_bytes()))
}

/// Whether `pid` has each of `vars`, a `NAME=VALUE`, in its environment.
///
/// # Errors
///
/// Where the process is there and its environment can't be read.
pub fn holds(pid: u32, vars: &[&str]) -> io::Result<bool> {
    settled(WITHIN, || Ok(begun(pid)? && environ_has(pid, vars)?))
}

fn environ_has(pid: u32, vars: &[&str]) -> io::Result<bool> {
    let Some(held) = read(pid, "environ")? else {
        return Ok(false);
    };
    if held.ends_with(b"\0") {
        Ok(vars.iter().all(|var| has(&held, var)))
    } else {
        let cut = format!("the environ of {pid}: cut at {} bytes", held.len());
        Err(io::Error::new(io::ErrorKind::UnexpectedEof, cut))
    }
}

/// Whether `pid` runs a program that `is` holds for.
///
/// # Errors
///
/// Where its program can't be read and may be one that `is` holds for.
pub fn runs(pid: u32, is: impl Fn(&Path) -> bool) -> io::Result<bool> {
    settled(WITHIN, || {
        if !begun(pid)? {
            return Ok(false);
        }
        match there(std::fs::read_link(format!("/proc/{pid}/exe"))) {
            Ok(program) => Ok(program.is_some_and(|program| is(&program))),
            Err(err) => {
                let line = read(pid, "cmdline")?.unwrap_or_default();
                if may_be(&line, is_ours(pid)?, &is) {
                    Err(io::Error::new(
                        err.kind(),
                        format!("the exe of {pid}: {err}"),
                    ))
                } else {
                    Ok(false)
                }
            }
        }
    })
}

/// Whether a process whose program can't be read may be one that `is` holds for: the first word of
/// its command line, `line`, says so, or it has no word yet and is a process of this user, in the
/// middle of its exec. One of another user without any is a thread of the kernel's.
fn may_be(line: &[u8], ours: bool, is: impl Fn(&Path) -> bool) -> bool {
    match line.split(|b| *b == 0).next().unwrap_or_default() {
        [] => ours,
        named => is(Path::new(&*String::from_utf8_lossy(named))),
    }
}

/// Whether `pid` is a process of this user, by its own real uid: its files in `/proc` are root's in
/// the middle of an exec.
fn is_ours(pid: u32) -> io::Result<bool> {
    let status = read(pid, "status")?.unwrap_or_default();
    let status = String::from_utf8_lossy(&status);
    let uids = status.lines().find_map(|line| line.strip_prefix("Uid:"));
    let real = uids.and_then(|uids| uids.split_whitespace().next()?.parse::<u32>().ok());
    Ok(real == Some(rustix::process::getuid().as_raw()))
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::process::{Command, Stdio};

    use super::*;

    /// A subshell is a fork of its shell that begins no program, here until its input ends.
    #[test]
    fn finds_a_process_but_not_its_child_that_has_begun_no_program_yet() {
        let mark = format!("a-look-{}", std::process::id());
        let mut shell = Command::new("sh")
            .args(["-c", "(echo up; read held); true", "sh", "one", "two"])
            .env("BZ_TEST_LOOK", &mark)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = String::new();
        let mut out = BufReader::new(shell.stdout.take().unwrap());
        out.read_line(&mut said).unwrap();
        assert_eq!(said, "up\n");

        let var = format!("BZ_TEST_LOOK={mark}");
        let look = |vars: &[&str], words: &[&str]| running(vars, with(words)).unwrap();
        assert_eq!(look(&[&var], &["one", "two"]), [shell.id()]);
        assert_eq!(look(&[&var], &["one", "three"]), [0; 0]);
        assert_eq!(look(&[&var, "NAME=other"], &["one"]), [0; 0]);

        let marked = |pid: &u32| environ_has(*pid, &[&var]).is_ok_and(|marked| marked);
        let both: Vec<u32> = all().unwrap().into_iter().filter(marked).collect();
        assert_eq!(both.len(), 2, "the shell and its subshell: {both:?}");
        let program = std::fs::read_link(format!("/proc/{}/exe", shell.id())).unwrap();
        for pid in both {
            let is_shell = pid == shell.id();
            assert_eq!(runs(pid, |exe| exe == program).unwrap(), is_shell);
            assert_eq!(holds(pid, &[&var]).unwrap(), is_shell);
        }

        drop(shell.stdin.take());
        assert!(shell.wait().unwrap().success());
    }

    #[test]
    fn takes_a_process_that_is_gone_for_none_and_one_it_may_not_read_for_an_error() {
        let gone = [io::ErrorKind::NotFound.into(), io::Error::from(Errno::SRCH)];
        for err in gone {
            assert_eq!(there::<()>(Err(err)).unwrap(), None);
        }
        let refused = there::<()>(Err(Errno::ACCESS.into())).map_err(|err| err.kind());
        assert_eq!(refused, Err(io::ErrorKind::PermissionDenied));
    }

    #[test]
    fn looks_again_at_what_an_exec_refuses_or_cuts_and_fails_only_where_it_stays() {
        type Look = Result<bool, io::ErrorKind>;
        const REFUSED: Look = Err(io::ErrorKind::PermissionDenied);
        const CUT: Look = Err(io::ErrorKind::UnexpectedEof);
        const OTHER: Look = Err(io::ErrorKind::InvalidData);
        let looked = |within: Duration, looks: &[Look]| {
            let mut made = 0;
            let settled = settled(within, || {
                made += 1;
                looks[looks.len().min(made) - 1].map_err(io::Error::from)
            });
            (settled.map_err(|err| err.kind()), made)
        };
        let long = Duration::from_secs(10);
        assert_eq!(looked(long, &[REFUSED, CUT, Ok(true)]), (Ok(true), 3));
        assert_eq!(looked(long, &[OTHER, Ok(true)]), (OTHER, 1));
        for stays in [REFUSED, CUT] {
            let (settled, made) = looked(APART, &[stays]);
            assert_eq!((settled, made > 1), (stays, true));
        }
    }

    #[test]
    fn a_program_it_may_not_read_may_be_the_one_by_its_first_word_or_while_it_has_none() {
        let is = |exe: &Path| exe == Path::new("/at/daemon");
        for (line, ours, may) in [
            (&b"/at/daemon\0serve\0"[..], false, true),
            (b"/at/other\0/at/daemon\0", true, false),
            (b"", true, true),
            (b"", false, false),
        ] {
            assert_eq!(may_be(line, ours, is), may, "{line:?} {ours}");
        }
    }
}
