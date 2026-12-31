//! The daemon's own copies of what a paired device confirmed, and a run of one. A copy is held to
//! what was confirmed before each run and written anew where it differs. It runs under no shell, in
//! few of the user's variables, in a process group of its own that is killed once it outlives its
//! time limit.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{Metadata, Permissions, symlink_metadata};
use std::io::{ErrorKind, Write as _};
use std::os::unix::fs::{
    DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bazhen_client::{errno_name, read_regular};
use bazhen_host_guard::{Ended, Ran, run_fed};
use bazhen_protocol::plugins::PLUGIN_TEXT_MAX;
use tokio::process::Command;

use crate::env::Env;
use crate::private_dir::{UnsafePrivateDir, ensure_private_dir};

/// What a run is given of the user's environment. One that needs a secret reads its own file.
const KEPT: [&str; 8] = [
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "TZ", "TMPDIR",
];
const KEPT_PREFIXES: [&str; 2] = ["LC_", "XDG_"];

/// A copy's folders: nothing can be written beside its files, which a script reads while it runs, after
/// they were compared.
const FOLDER_MODE: u32 = 0o500;

/// How long a copy that can't start for being open to write is left before it is tried again: a
/// process the daemon starts holds what the daemon has open until it runs its own program.
const BUSY: Duration = Duration::from_millis(200);

/// A file of a copy.
#[derive(Clone, Copy)]
pub(crate) struct CopyFile<'a> {
    /// Its path in the copy's folder: names alone.
    pub(crate) path: &'a str,
    pub(crate) text: &'a str,
    pub(crate) is_program: bool,
}

impl CopyFile<'_> {
    const fn mode(&self) -> u32 {
        if self.is_program { 0o500 } else { 0o400 }
    }

    /// Whether its path stays in the copy's folder, wherever it was read from.
    fn is_within(&self) -> bool {
        self.path
            .split('/')
            .all(|name| !["", ".", ".."].contains(&name))
    }
}

/// What a copy is held to.
pub(crate) struct Meant<'a> {
    /// What was confirmed, by its name, for a refusal to say.
    pub(crate) name: &'a str,
    /// The folder it is alone in, by its name in the folder of copies: the digest of all below.
    pub(crate) folder: &'a str,
    pub(crate) files: &'a [CopyFile<'a>],
}

impl Meant<'_> {
    /// Its folders by their paths in the copy's, that one first and each before those in it.
    fn folders(&self) -> BTreeSet<&Path> {
        self.files
            .iter()
            .flat_map(|file| Path::new(file.path).ancestors().skip(1))
            .collect()
    }
}

/// A copy made ready: its folder, and whether it had to be written just now.
#[derive(Debug)]
pub(crate) struct Ready {
    pub(crate) folder: PathBuf,
    pub(crate) written: bool,
}

/// Why a copy wasn't made ready.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CopyError {
    #[error("can't clear the folder of {name}: {err}")]
    Uncleared { name: String, err: std::io::Error },
    #[error("a file of {0} has a path that isn't one in its folder")]
    Outside(String),
    #[error("can't copy {name}: {err}")]
    Unwritten { name: String, err: std::io::Error },
    #[error("the copy of {0} isn't what was confirmed")]
    Differs(String),
    #[error(transparent)]
    Folder(#[from] UnsafePrivateDir),
}

/// How one run ended.
#[derive(Clone, PartialEq, Eq)]
pub struct Outcome {
    /// None where it didn't exit by itself, which `problem` then explains.
    pub exit_code: Option<i32>,
    pub problem: Option<String>,
    /// The start of what it printed, as `stderr` is.
    pub stdout: String,
    /// Whether it printed more than was kept of it, which is no failure by itself.
    pub cut: bool,
    /// Whether what was kept of it is UTF-8. What isn't stands in `stdout` as U+FFFD.
    pub is_text: bool,
    pub stderr: String,
}

/// What was printed may be anything: it shows only how long that is.
impl std::fmt::Debug for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Outcome")
            .field("exit_code", &self.exit_code)
            .field("problem", &self.problem)
            .field("stdout", &self.stdout.len())
            .field("cut", &self.cut)
            .field("is_text", &self.is_text)
            .field("stderr", &self.stderr.len())
            .finish()
    }
}

/// What one run at a time of one of the human's scripts holds.
pub type Turn = tokio::sync::OwnedMutexGuard<()>;

/// The copies in one folder, and whose turn it is to run.
#[derive(Default)]
pub(crate) struct Copies {
    folder: PathBuf,
    uid: u32,
    env: Env,
    /// Held while a copy is written or cleared.
    writing: Mutex<()>,
    /// Each name's turn to run: one run of each at a time.
    turns: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Copies {
    /// The copies in `folder`, which is `uid`'s. A run is given [`KEPT`] of `env`.
    pub(crate) fn new(folder: PathBuf, uid: u32, mut env: Env) -> Self {
        env.retain(|name, _| {
            name.to_str().is_some_and(|name| {
                KEPT.contains(&name) || KEPT_PREFIXES.iter().any(|kept| name.starts_with(kept))
            })
        });
        Self {
            folder,
            uid,
            env,
            ..Self::default()
        }
    }

    /// The same, each run given `value` as `name` beside what it has of the user's.
    pub(crate) fn given(mut self, name: &str, value: &str) -> Self {
        self.env.insert(OsString::from(name), OsString::from(value));
        self
    }

    /// The turn to run `name`, which one run at a time holds.
    pub(crate) fn turn(&self, name: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(turns.entry(name.to_owned()).or_default())
    }

    /// Runs the program of a copy with `input` on its stdin, for at most `limit`, and keeps the first
    /// `kept` bytes of each thing it prints. `ready` makes the
    /// copy ready and says where the program is; it is asked before each start. Dropping what this
    /// answers ends the run.
    pub(crate) async fn run<E, F: Future<Output = Result<PathBuf, E>>>(
        &self,
        input: &[u8],
        limit: Duration,
        kept: usize,
        ready: impl Fn() -> F,
    ) -> Result<Outcome, E> {
        let start = |program: PathBuf| {
            let mut command = Command::new(program);
            // Not the copy's folder: what a run wrote there would go at the next one's start.
            command.env_clear().envs(&self.env).current_dir("/");
            run_fed(command, input, kept, limit)
        };
        let mut ran = start(ready().await?).await;
        if matches!(&ran, Ok(Ran { ended: Ended::Unstarted(err), .. })
            if err.kind() == ErrorKind::ExecutableFileBusy)
        {
            tokio::time::sleep(BUSY).await;
            ran = start(ready().await?).await;
        }
        Ok(answer(limit, ran))
    }

    /// The copy of what is `meant`, alone in its folder. One whose files are as they should be is
    /// never written again, as a run of it may be under way: what lies beside them goes.
    pub(crate) fn ready(&self, meant: &Meant<'_>) -> Result<Ready, CopyError> {
        if !meant.files.iter().all(CopyFile::is_within) {
            return Err(CopyError::Outside(meant.name.to_owned()));
        }
        let folder = self.folder.join(meant.folder);
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        // Before a copy in it counts as good: in place of the folder, a link leads to another's.
        ensure_private_dir(&self.folder, self.uid)?;
        if self.holds(&folder, meant) {
            clear_beside(&folder, meant).map_err(|err| CopyError::Uncleared {
                name: meant.name.to_owned(),
                err,
            })?;
            return Ok(Ready {
                folder,
                written: false,
            });
        }
        write(&folder, meant).map_err(|err| CopyError::Unwritten {
            name: meant.name.to_owned(),
            err,
        })?;
        if !self.holds(&folder, meant) {
            return Err(CopyError::Differs(meant.name.to_owned()));
        }
        Ok(Ready {
            folder,
            written: true,
        })
    }

    /// Whether each file that is `meant` is in `folder` as it should be, in folders of the user's
    /// own. A link is neither, wherever it leads.
    fn holds(&self, folder: &Path, meant: &Meant<'_>) -> bool {
        let own = |path: &Path, is: fn(&Metadata) -> bool| {
            symlink_metadata(path)
                .ok()
                .filter(|meta| is(meta) && meta.uid() == self.uid)
        };
        // The folders first: what is in one that is a link is another folder's.
        meant
            .folders()
            .into_iter()
            .all(|below| own(&in_folder(folder, below), Metadata::is_dir).is_some())
            && meant.files.iter().all(|file| {
                let path = folder.join(file.path);
                own(&path, Metadata::is_file).is_some_and(|meta| mode(&meta) == file.mode())
                    && read_regular(&path, PLUGIN_TEXT_MAX as u64)
                        .is_ok_and(|bytes| bytes == file.text.as_bytes())
            })
    }
}

/// The folder at `below` in `folder`, or `folder` itself where that is empty: joined, it would end
/// in a slash, which follows a link.
fn in_folder(folder: &Path, below: &Path) -> PathBuf {
    if below.as_os_str().is_empty() {
        folder.to_owned()
    } else {
        folder.join(below)
    }
}

fn mode(meta: &Metadata) -> u32 {
    meta.mode() & 0o7777
}

fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    std::fs::set_permissions(path, Permissions::from_mode(mode))
}

/// Removes what is at `path`, with the folders in it that can't be written.
pub(crate) fn clear(path: &Path) -> std::io::Result<()> {
    match symlink_metadata(path) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
        Ok(meta) if meta.is_dir() => {
            set_mode(path, 0o700)?;
            for entry in std::fs::read_dir(path)? {
                clear(&entry?.path())?;
            }
            std::fs::remove_dir(path)
        }
        Ok(_) => std::fs::remove_file(path),
    }
}

/// Removes what a run, or anything else, left in `folder` beside what is `meant`, and sets the
/// modes of its folders right.
fn clear_beside(folder: &Path, meant: &Meant<'_>) -> std::io::Result<()> {
    let folders = meant.folders();
    let is_meant = |path: &Path| {
        path.strip_prefix(folder).is_ok_and(|below| {
            folders.contains(below) || meant.files.iter().any(|file| Path::new(file.path) == below)
        })
    };
    for below in &folders {
        let path = in_folder(folder, below);
        // First, as one that can't be read can't be cleared.
        if mode(&symlink_metadata(&path)?) != FOLDER_MODE {
            set_mode(&path, FOLDER_MODE)?;
        }
        let mut beside = Vec::new();
        for entry in std::fs::read_dir(&path)? {
            let entry = entry?.path();
            if !is_meant(&entry) {
                beside.push(entry);
            }
        }
        if beside.is_empty() {
            continue;
        }
        set_mode(&path, 0o700)?;
        for left in beside {
            clear(&left)?;
        }
        set_mode(&path, FOLDER_MODE)?;
    }
    Ok(())
}

/// Puts what is `meant` in `folder`, in place of whatever is there. A crash midway leaves a folder
/// that doesn't hold up, which the next run writes again.
fn write(folder: &Path, meant: &Meant<'_>) -> std::io::Result<()> {
    clear(folder)?;
    let folders = meant.folders();
    for below in &folders {
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(in_folder(folder, below))?;
    }
    for file in meant.files {
        let mut copy = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(file.mode())
            .open(folder.join(file.path))?;
        copy.write_all(file.text.as_bytes())?;
        copy.set_permissions(Permissions::from_mode(file.mode()))?;
    }
    for below in &folders {
        set_mode(&in_folder(folder, below), FOLDER_MODE)?;
    }
    Ok(())
}

/// How the run that `ended` failed, if it did, in words that hold nothing the script printed.
pub fn failure(ended: &Outcome) -> Option<String> {
    match (ended.exit_code, &ended.problem) {
        (Some(0), None) => None,
        (_, Some(problem)) => Some(problem.clone()),
        (Some(code), None) => Some(format!("it exited with {code}")),
        (None, None) => Some("how it ended isn't known".to_owned()),
    }
}

/// How a run `ran`, given `limit`, ended.
fn answer(limit: Duration, ran: Result<Ran, bazhen_host_guard::Error>) -> Outcome {
    let past = format!("it didn't end within {} seconds", limit.as_secs());
    let ran = match ran {
        Ok(ran) => ran,
        Err(err) => {
            return Outcome {
                exit_code: None,
                problem: Some(format!("{past}, and couldn't be ended: {err}")),
                stdout: String::new(),
                cut: false,
                is_text: true,
                stderr: String::new(),
            };
        }
    };
    let (stdout, stderr) = ran.text();
    let is_text = std::str::from_utf8(ran.stdout()).is_ok();
    let (exit_code, problem) = match ran.ended {
        Ended::Exited(status) => match status.code() {
            Some(code) => (Some(code), None),
            None => (None, Some("a signal ended it".to_owned())),
        },
        Ended::TimedOut => (None, Some(past)),
        Ended::Unstarted(err) => (
            None,
            Some(format!("it couldn't start: {}", errno_name(&err))),
        ),
        Ended::Unwaited(err) => (
            None,
            Some(format!("it couldn't be waited for: {}", errno_name(&err))),
        ),
    };
    Outcome {
        exit_code,
        problem,
        stdout,
        cut: ran.cut,
        is_text,
        stderr,
    }
}

#[cfg(test)]
mod tests;
