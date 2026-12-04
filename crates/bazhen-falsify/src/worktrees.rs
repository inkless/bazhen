//! falsify's temporary worktrees: each locked under the pid of the run that made it, removed
//! however the run ends but by a SIGKILL, and swept by a later run once that pid is gone.

use std::fs;
use std::path::{Path, PathBuf};

use bazhen_rails::Env;
use rustix::process::Pid;

use crate::rust_half::{Unjudged, WORKTREE_PREFIX, git};

const LOCK_PREFIX: &str = "bz-falsify pid=";

/// The reason a worktree of this run is locked with.
fn lock_reason() -> String {
    format!("{LOCK_PREFIX}{}", std::process::id())
}

/// The `bz-falsify-` worktrees in `git worktree list --porcelain` output whose locking pid isn't
/// `alive`.
#[must_use]
pub fn stale_worktrees(porcelain: &str, alive: &dyn Fn(u32) -> bool) -> Vec<String> {
    porcelain
        .split("\n\n")
        .filter_map(|block| {
            let path = block.lines().find_map(|l| l.strip_prefix("worktree "))?;
            let pid = block
                .lines()
                .find_map(|l| l.strip_prefix("locked "))?
                .strip_prefix(LOCK_PREFIX)
                .filter(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))?
                .parse::<u32>()
                .ok()?;
            let name = path.rsplit('/').next().unwrap_or(path);
            (name.starts_with(WORKTREE_PREFIX) && !alive(pid)).then(|| path.to_owned())
        })
        .collect()
}

/// Whether a run with `pid` may still be using its worktree. An init or no pid can't be one; a
/// pid the check refuses, or can't answer for, counts as alive, so its worktree is kept.
fn alive(pid: u32) -> bool {
    pid > 1
        && i32::try_from(pid)
            .ok()
            .and_then(Pid::from_raw)
            .is_none_or(|pid| bazhen_host_guard::is_alive(pid).unwrap_or(true))
}

/// Removes the worktree at `dir` of the repository at `top`, as far as it can: what is left, the
/// next run's sweep removes.
fn remove(dir: &Path, top: &Path, env: &Env) {
    let dir_text = dir.to_string_lossy().into_owned();
    // Already unlocked or gone.
    let quiet = |args: &[&str]| git(args, top, env).ok();
    quiet(&["worktree", "unlock", &dir_text]);
    quiet(&["worktree", "remove", "--force", &dir_text]);
    if dir.exists() {
        // `worktree remove` refused, a file it couldn't delete: delete the folder, then drop the
        // registration, which `prune` does for a missing folder. A folder it can't delete is left
        // for the sweep, as a run a signal ended leaves one.
        let _ = fs::remove_dir_all(dir);
        quiet(&["worktree", "prune"]);
    }
}

/// Removes the worktrees of earlier runs that died before removing their own. Never touches
/// another's.
///
/// # Errors
///
/// git couldn't list the worktrees.
pub fn sweep_stale(top: &Path, env: &Env) -> Result<(), Unjudged> {
    let listed = git(&["worktree", "list", "--porcelain"], top, env)?;
    for path in stale_worktrees(&listed, &alive) {
        remove(Path::new(&path), top, env);
    }
    Ok(())
}

/// A detached worktree, removed when dropped.
#[derive(Debug)]
pub struct Worktree {
    pub dir: PathBuf,
    top: PathBuf,
    env: Env,
}

impl Worktree {
    /// A detached worktree of `commit` at `dir`, locked in the same step as it is made, so a
    /// crash can never leave an unlocked, and so never swept, worktree behind.
    ///
    /// # Errors
    ///
    /// git couldn't make it.
    pub fn add(top: &Path, env: &Env, dir: &Path, commit: &str) -> Result<Self, Unjudged> {
        let dir_text = dir.to_string_lossy().into_owned();
        let reason = lock_reason();
        git(
            &[
                "worktree", "add", "--quiet", "--detach", "--lock", "--reason", &reason, &dir_text,
                commit,
            ],
            top,
            env,
        )?;
        Ok(Self {
            dir: dir.to_owned(),
            top: top.to_owned(),
            env: env.clone(),
        })
    }
}

impl Drop for Worktree {
    fn drop(&mut self) {
        remove(&self.dir, &self.top, &self.env);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_a_falsify_worktree_as_stale_only_when_its_locking_pid_is_gone() {
        let porcelain = [
            "worktree /repo\nHEAD abc\nbranch refs/heads/main",
            "worktree /tmp/bz-falsify-1-2\nHEAD abc\ndetached\nlocked bz-falsify pid=10",
            "worktree /tmp/bz-falsify-3-4\nHEAD abc\ndetached\nlocked bz-falsify pid=20",
            "worktree /tmp/other\nHEAD abc\ndetached\nlocked bz-falsify pid=10",
            "worktree /tmp/bz-falsify-5-6\nHEAD abc\ndetached\nlocked someone else's",
            "worktree /tmp/bz-falsify-7-8\nHEAD abc\ndetached\nlocked bz-falsify pid=",
            "worktree /tmp/bz-falsify-9-0\nHEAD abc\ndetached",
        ]
        .join("\n\n");
        assert_eq!(
            stale_worktrees(&porcelain, &|pid| pid == 20),
            ["/tmp/bz-falsify-1-2"]
        );
    }
}
