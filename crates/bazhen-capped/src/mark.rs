//! The mark a run hands its command, by which `scripts/capped-runner.sh` knows that a run encloses
//! it and runs a test binary under that run's own binary, with no build: `BZ_CAPPED_RUN`, which is
//! `pid:start:dev:ino`. The runner finds `pid` among its ancestors, matches its start, so a reused
//! pid isn't taken for the run, and matches the device and inode of the binary it opens, so a
//! bash, make or nextest whose pid the mark names never runs a test's argv.

use std::ffi::OsString;
use std::os::unix::fs::MetadataExt as _;
use std::path::PathBuf;
use std::time::Duration;

use crate::args::Usage;
use crate::helper::output;
use crate::sys::close_inherited;

/// Names the mark.
pub const RUN_ENV: &str = "BZ_CAPPED_RUN";

/// Names, on macOS, the path of the run's binary, which the runner checks and runs: macOS has no
/// `/proc` to open it through.
pub const EXE_ENV: &str = "BZ_CAPPED_EXE";

/// What the runner passes before capped's own arguments when it runs it through a descriptor: the
/// descriptor, which capped closes so its command doesn't inherit it.
pub const EXE_FD_FLAG: &str = "--exe-fd";

/// The descriptor an argv starts with, `--exe-fd <3-9>`, and the argv after it; none and the whole
/// argv for one that doesn't start so.
///
/// # Errors
///
/// `Usage` for an `--exe-fd` with no single digit from 3 to 9 after it, which the runner never
/// passes.
pub fn split_exe_fd(argv: &[String]) -> Result<(Option<i32>, &[String]), Usage> {
    match argv {
        [flag, fd, rest @ ..] if flag == EXE_FD_FLAG => match fd.as_bytes() {
            [digit @ b'3'..=b'9'] => Ok((Some(i32::from(digit - b'0')), rest)),
            _ => Err(Usage::Shape),
        },
        [flag] if flag == EXE_FD_FLAG => Err(Usage::Shape),
        _ => Ok((None, argv)),
    }
}

/// What a capped the runner started through descriptor `fd` does once it has its name: closes
/// `fd`, so its command doesn't inherit it.
///
/// # Errors
///
/// When the close fails.
pub fn take_exe_fd(fd: i32) -> std::io::Result<()> {
    close_inherited(fd)
}

/// What every capped does first on Linux: names itself "bazhen-capped", which an exec through a
/// descriptor (the runner's, or falsify's pinned copy) or through `/proc/<pid>/exe` (a scope's)
/// names otherwise, so the scans that look for a capped by name find it. macOS names a process by
/// its path, which capped's is.
///
/// # Errors
///
/// When the name can't be set.
pub fn take_own_name() -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    crate::sys::name_self()?;
    Ok(())
}

/// A process's start as macOS's `ps -o lstart=` gives it, in the C locale, with each run of
/// spaces and colons made one `_`, as the runner makes it, so the mark splits on `:`.
#[must_use]
pub fn start_token(lstart: &str) -> String {
    lstart
        .split([' ', ':', '\n'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

/// The variables that mark this process's run for its command: none when it can't name its own
/// start or binary, so a mark an enclosing run set, still an ancestor's, is handed on as it was.
pub(crate) fn own_mark() -> Vec<(&'static str, OsString)> {
    let pid = std::process::id();
    let (start, exe) = if cfg!(target_os = "macos") {
        let args = ["LC_ALL=C", "ps", "-o", "lstart=", "-p", &pid.to_string()].map(str::to_owned);
        let lstart = output("env", &args, Duration::from_secs(10)).ok().flatten();
        (
            lstart.map(|l| start_token(&l)),
            std::env::current_exe().ok(),
        )
    } else {
        let line = std::fs::read("/proc/self/stat").unwrap_or_default();
        let start = bazhen_pid::stat::start_ticks(&line).map(|t| t.to_string());
        (start, Some(PathBuf::from("/proc/self/exe")))
    };
    let Some((start, exe)) = start.filter(|s| !s.is_empty()).zip(exe) else {
        return Vec::new();
    };
    let Ok(binary) = std::fs::metadata(&exe) else {
        return Vec::new();
    };
    let mark = format!("{pid}:{start}:{}:{}", binary.dev(), binary.ino());
    let mut vars = vec![(RUN_ENV, OsString::from(mark))];
    if cfg!(target_os = "macos") {
        vars.push((EXE_ENV, exe.into_os_string()));
    }
    vars
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn takes_the_runners_descriptor_off_the_front_of_the_argv_alone() {
        let passed = words(&["--exe-fd", "3", "--test-binary", "--", "t"]);
        assert_eq!(split_exe_fd(&passed), Ok((Some(3), &passed[2..])));
        let plain = words(&["--test-binary", "--", "--exe-fd", "3"]);
        assert_eq!(split_exe_fd(&plain), Ok((None, &plain[..])));
        for bad in [
            &["--exe-fd"][..],
            &["--exe-fd", "2"],
            &["--exe-fd", "10"],
            &["--exe-fd", "x"],
        ] {
            assert_eq!(split_exe_fd(&words(bad)), Err(Usage::Shape), "{bad:?}");
        }
    }

    #[test]
    fn makes_a_start_one_token_that_has_no_colon() {
        assert_eq!(
            start_token(" Mon Nov  3 04:41:50 2026\n"),
            "Mon_Nov_3_04_41_50_2026"
        );
        assert_eq!(start_token(""), "");
    }

    #[test]
    fn marks_this_process_with_its_pid_start_and_binary() {
        let vars = own_mark();
        let (name, mark) = &vars[0];
        let mark = mark.to_str().unwrap();
        let fields: Vec<&str> = mark.split(':').collect();
        let binary = std::fs::metadata(std::env::current_exe().unwrap()).unwrap();
        let expected = [
            std::process::id().to_string(),
            binary.dev().to_string(),
            binary.ino().to_string(),
        ];
        assert_eq!(
            (*name, fields.len(), [fields[0], fields[2], fields[3]]),
            (RUN_ENV, 4, expected.each_ref().map(String::as_str))
        );
    }
}
