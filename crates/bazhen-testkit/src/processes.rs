//! The processes that run, found by what they run, as Linux shows them.
//!
//! A child shows its parent's command line, environment and program until it begins one of its own,
//! so a look at that moment finds two where one runs. The kernel marks such a child, and it is left
//! out here. A process that is gone is no process, but one that is there and can't be read is an
//! error: a test that waits until none is left would take it for the last one's end.

use std::io;
use std::path::{Path, PathBuf};

use bazhen_pid::stat::stat_field;
use rustix::io::Errno;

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
/// that forks on purpose and goes on without a program never has.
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
    Ok(flags & NOT_BEGUN == 0)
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
        if !begun(pid)? {
            continue;
        }
        // Anyone may read a command line, but an environment only its own user, so that is asked
        // of those alone that have the words.
        let line = read(pid, "cmdline")?.unwrap_or_default();
        if is(&line.split(|b| *b == 0).collect::<Vec<_>>())
            && read(pid, "environ")?.is_some_and(|held| vars.iter().all(|var| has(&held, var)))
        {
            found.push(pid);
        }
    }
    Ok(found)
}

/// Whether a command line has each of `words`, for [`running`].
pub fn with(words: &[&str]) -> impl Fn(&[&[u8]]) -> bool {
    move |line| words.iter().all(|word| line.contains(&word.as_bytes()))
}

/// Whether `pid` runs a program that `is` holds for.
///
/// # Errors
///
/// Where its program can't be read and its command line names one that `is` holds for.
pub fn runs(pid: u32, is: impl Fn(&Path) -> bool) -> io::Result<bool> {
    if !begun(pid)? {
        return Ok(false);
    }
    let program = std::fs::read_link(format!("/proc/{pid}/exe"));
    is_one(program, &read(pid, "cmdline")?.unwrap_or_default(), is)
}

/// Whether `is` holds for `program`, as it was read. Another user's can't be, which is an error only
/// where the first word of its command line, `line`, says that it is one.
fn is_one(
    program: io::Result<PathBuf>,
    line: &[u8],
    is: impl Fn(&Path) -> bool,
) -> io::Result<bool> {
    match there(program) {
        Ok(program) => Ok(program.is_some_and(|program| is(&program))),
        Err(err) => {
            let named = line.split(|b| *b == 0).next().unwrap_or_default();
            let named = String::from_utf8_lossy(named);
            if is(Path::new(&*named)) {
                Err(io::Error::new(err.kind(), format!("{named}: {err}")))
            } else {
                Ok(false)
            }
        }
    }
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
        assert_eq!(
            running(&[&var], with(&["one", "two"])).unwrap(),
            [shell.id()]
        );
        assert_eq!(running(&[&var], with(&["one", "three"])).unwrap(), [0; 0]);
        assert_eq!(
            running(&[&var, "NAME=other"], with(&["one"])).unwrap(),
            [0; 0]
        );

        let program = std::fs::read_link(format!("/proc/{}/exe", shell.id())).unwrap();
        let marked =
            |pid: &u32| read(*pid, "environ").is_ok_and(|e| e.is_some_and(|e| has(&e, &var)));
        let ran: Vec<u32> = all().unwrap().into_iter().filter(marked).collect();
        assert_eq!(ran.len(), 2, "the shell and its subshell: {ran:?}");
        let ran = ran
            .into_iter()
            .filter(|pid| runs(*pid, |exe| exe == program).unwrap());
        assert_eq!(ran.collect::<Vec<_>>(), [shell.id()]);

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
    fn fails_on_a_program_it_may_not_read_only_where_the_command_line_names_it() {
        let is = |exe: &Path| exe == Path::new("/at/daemon");
        let refused = || Err(io::Error::from(Errno::ACCESS));
        assert!(is_one(refused(), b"/at/daemon\0serve\0", is).is_err());
        assert!(!is_one(refused(), b"/at/other\0/at/daemon\0", is).unwrap());
        assert!(!is_one(Err(Errno::NOENT.into()), b"/at/daemon\0", is).unwrap());
        assert!(is_one(Ok("/at/daemon".into()), b"renamed\0", is).unwrap());
    }
}
