//! Which steps of a shell's report were reached, for a test whose line never arrived: the shell
//! gets no word of a failed step, so without this every one of them looks the same.

use std::env;
use std::fmt::Display;
use std::fs::File;
use std::io::Write as _;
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
