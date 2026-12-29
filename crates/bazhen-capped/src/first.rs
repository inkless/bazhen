//! A run goes first: where the whole machine runs out of memory, the kernel ends a process of a
//! capped run before anything that nobody marked, such as an editor, a browser or an agent.

use std::io;

/// This process's mark, from -1000 (never) to 1000 (first), which what it starts inherits.
const MARK: &str = "/proc/self/oom_score_adj";

/// The mark of a run. Each point weighs a thousandth of the machine's memory, so at 700 the
/// smallest process of a run goes before one marked 0 that holds two thirds of it. A systemd user
/// manager gives what it starts 100 or 200, and Chromium its pages 300.
const FIRST: i32 = 700;

/// Marks this process, and so all it starts from here on, to go first. One marked to go sooner
/// stays as it is. Inside a run all are marked alike, so its own cap still ends its biggest.
/// macOS has no such mark. A run that can't be marked goes on, and says so: its caps hold without.
pub(crate) fn go_first(say: impl Fn(&str)) {
    if let Err(error) = marked() {
        say(&format!(
            "capped: couldn't mark the run to go first when memory runs out: {error}"
        ));
    }
}

fn marked() -> io::Result<()> {
    if !cfg!(target_os = "linux") {
        return Ok(());
    }
    let now = std::fs::read_to_string(MARK)?;
    if now.trim().parse::<i32>().is_ok_and(|now| now >= FIRST) {
        return Ok(());
    }
    std::fs::write(MARK, FIRST.to_string())
}
