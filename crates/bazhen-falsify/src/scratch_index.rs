//! An index of falsify's own, where a break is applied to be read: neither the checkout's index nor
//! its files change.

use std::fs;
use std::io::{self, Write as _};
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use bazhen_rails::Env;

use crate::rust_half::{Unjudged, git, isolated};
use crate::vitest_half::{fresh_name, tmp_dir};

/// The folder of a scratch index starts so.
const GUARD_INDEX_PREFIX: &str = "bz-falsify-guard-";

/// What a git call that may fail came to: its stdout, or its exit code and what it said on stderr.
pub(crate) type Said = Result<String, (Option<i32>, String)>;

/// `git` with `input` on its stdin, in `dir`, with `env` as it is. A failure is what git said; a
/// signal that killed it, or one that couldn't start, ends the run.
pub(crate) fn git_with(
    args: &[&str],
    dir: &Path,
    env: &Env,
    input: Option<&str>,
) -> Result<Said, Unjudged> {
    git_read(args, dir, env, (input, Reads::Lossily))
}

/// How what git printed is read as text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reads {
    Lossily,
    /// Ending the run on what isn't UTF-8.
    Exactly,
}

fn git_read(
    args: &[&str],
    dir: &Path,
    env: &Env,
    (input, reads): (Option<&str>, Reads),
) -> Result<Said, Unjudged> {
    let mut child = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_clear()
        .envs(env)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdin = child.stdin.take();
    let out = thread::scope(|s| {
        // Written beside the read, so neither pipe fills while git waits on the other.
        let writer = s.spawn(move || match (stdin, input) {
            (Some(mut w), Some(text)) => w.write_all(text.as_bytes()),
            _ => Ok(()),
        });
        let out = child.wait_with_output();
        let wrote = writer
            .join()
            .map_err(|_| io::Error::other("writing git's input panicked"))?;
        // A git that stopped reading has failed, and says why.
        match wrote {
            Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e),
            _ => out,
        }
    })?;
    if let Some(signal) = out.status.signal() {
        return Err(Unjudged::Refused(format!(
            "falsify: git {} was killed by signal {signal}",
            args.join(" ")
        )));
    }
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    Ok(if out.status.success() {
        if reads == Reads::Exactly && std::str::from_utf8(&out.stdout).is_err() {
            return Err(Unjudged::Refused(format!(
                "falsify: git {} printed what isn't valid UTF-8",
                args.join(" ")
            )));
        }
        Ok(text(&out.stdout))
    } else {
        Err((out.status.code(), text(&out.stderr).trim().to_owned()))
    })
}

/// `said`, or the run ends on what git said when it failed.
pub(crate) fn surely(args: &[&str], said: Said) -> Result<String, Unjudged> {
    said.map_err(|(_, e)| Unjudged::Refused(format!("falsify: git {} failed: {e}", args.join(" "))))
}

/// An index of falsify's own, in a folder it made under the temp dir, removed when dropped.
pub(crate) struct ScratchIndex {
    folder: PathBuf,
    index: PathBuf,
}

impl ScratchIndex {
    pub(crate) fn new(env: &Env) -> Result<Self, Unjudged> {
        let folder = tmp_dir(env).join(fresh_name(GUARD_INDEX_PREFIX));
        fs::create_dir(&folder)?;
        Ok(Self {
            index: folder.join("index"),
            folder,
        })
    }

    /// `git` in the checkout at `top`, on this index. `isolated` strips `GIT_INDEX_FILE`, so
    /// without it a `read-tree` would replace the developer's index and an `apply --cached` stage
    /// a break there. Refuses any index that isn't in a folder falsify made under the temp dir, or
    /// is the checkout's own.
    pub(crate) fn git(
        &self,
        checkout: (&Path, &Env),
        args: &[&str],
        input: Option<&str>,
    ) -> Result<Said, Unjudged> {
        self.read(checkout, args, (input, Reads::Lossily))
    }

    /// What `git` (`args`), as [`Self::git`], printed of a file. One that isn't UTF-8 ends the run:
    /// read lossily, two different files could look the same.
    pub(crate) fn git_exactly(
        &self,
        checkout: (&Path, &Env),
        args: &[&str],
    ) -> Result<Said, Unjudged> {
        self.read(checkout, args, (None, Reads::Exactly))
    }

    fn read(
        &self,
        (top, env): (&Path, &Env),
        args: &[&str],
        input: (Option<&str>, Reads),
    ) -> Result<Said, Unjudged> {
        let own = top.join(git(&["rev-parse", "--git-path", "index"], top, env)?.trim());
        let real = |p: &Path| fs::canonicalize(p).ok();
        let folder = real(&self.folder);
        let safe = self.index.is_absolute()
            && self.index.parent() == Some(self.folder.as_path())
            && self
                .folder
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(GUARD_INDEX_PREFIX))
            && folder.is_some()
            && folder.as_deref().and_then(Path::parent) == real(&tmp_dir(env)).as_deref()
            && self.index != own
            && own.parent().and_then(real) != folder;
        if !safe {
            return Err(Unjudged::Refused(format!(
                "falsify: refusing to use {} as a scratch index",
                self.index.display()
            )));
        }
        let mut env = isolated(env);
        env.insert("GIT_INDEX_FILE".into(), self.index.clone().into_os_string());
        git_read(args, top, &env, input)
    }
}

impl Drop for ScratchIndex {
    fn drop(&mut self) {
        // A folder it can't delete holds only an index, under the temp dir.
        let _ = fs::remove_dir_all(&self.folder);
    }
}
