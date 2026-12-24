//! Which steps of a shell's report were reached, for a test whose line never arrived: the shell
//! gets no word of a failed step, so without this every one of them looks the same.

use std::env;
use std::fmt::Display;
use std::fs::File;
use std::io::{self, Write as _};
use std::time::{SystemTime, UNIX_EPOCH};

/// Names the file the steps go to. Only tests set it; nothing is written where it is unset.
const FILE: &str = "BAZHEN_TEST_HOOK_TRACE";

/// Adds `what` to the file, with when it was reached, in epoch microseconds, and by which process.
/// `what` never holds the line or the token.
pub(crate) fn step(what: impl Display) {
    let Some(path) = env::var_os(FILE) else {
        return;
    };
    let Ok(mut file) = File::options().append(true).create(true).open(path) else {
        return;
    };
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_micros());
    let pid = std::process::id();
    let _ = file.write_all(format!("{at} hook {pid}: {what}\n").as_bytes());
}

/// What the trace says of a copy that ends because `call` failed. The group is the one it is in by
/// now: the original's own `setpgid` may have moved it since the copy's failed.
pub(crate) fn cant_leave(call: &str, err: &io::Error) -> String {
    let pid = std::process::id();
    let group = bazhen_pid::own_group();
    let session = bazhen_pid::session(None);
    format!(
        "the copy can't leave the shell: {call}: {err}; pid {pid}, now in group {group:?}, \
         session {session:?}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_call_that_kept_a_copy_in_the_shell_and_where_the_copy_was() {
        let err = io::Error::from_raw_os_error(libc::EPERM);
        let pid = std::process::id();
        let group = bazhen_pid::own_group();
        let session = bazhen_pid::session(None).unwrap();
        assert_eq!(
            cant_leave("open /dev/null", &err),
            format!(
                "the copy can't leave the shell: open /dev/null: Operation not permitted \
                 (os error 1); pid {pid}, now in group {group:?}, session Ok({session:?})"
            )
        );
    }
}
