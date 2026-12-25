//! The programs the human names in `config.toml` and confirms from a paired device. What runs is
//! the daemon's own copy of the text a device confirmed: an edit to the file, or to `config.toml`,
//! waits to be confirmed, and the copy confirmed before runs until then.
//!
//! A copy is held to its confirmed text before each run and written again where it differs. It
//! runs under no shell, in few of the user's variables, in a process group of its own that is
//! killed once it outlives the time limit confirmed with it.
//!
//! `answers.toml` is confirmed as a program is, under its file's name, which no program can have. It
//! is never run: a permission request that opens is asked as the list a device confirmed says.

use std::collections::BTreeMap;
use std::fs::Permissions;
use std::io::{ErrorKind, Write as _};
use std::os::unix::fs::{
    DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bazhen_client::{Unread, errno_name, read_regular};
use bazhen_host_guard::{Ended, OUTPUT_MAX, Ran, run_fed};
use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::programs::{PROGRAM_TEXT_MAX, ProgramOffer, ProgramText, TryProgramResponse};
use bazhen_store::Confirmation;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::answers::{ANSWERS_FILE, Answers, AskTable, Asks, parse_answers};
use crate::config::{NamedProgram, NamedPrograms};
use crate::devices::{sha256_hex, unprintable};
use crate::env::Env;
use crate::keys::shown;
use crate::paired::NotPaired;
use crate::private_dir::ensure_private_dir;
use crate::writer::Writer;

/// What a program is given of the user's environment. One that needs a secret reads its own file.
const KEPT: [&str; 8] = [
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "TZ", "TMPDIR",
];
const KEPT_PREFIXES: [&str; 2] = ["LC_", "XDG_"];

/// How long a copy that can't start for being open to write is left before it is tried again: a
/// process the daemon starts holds what the daemon has open until it runs its own program.
const BUSY: Duration = Duration::from_millis(200);

/// Why a program wasn't offered, confirmed, stopped or run.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ProgramError {
    #[error("config.toml names no program {0}")]
    Unknown(String),
    #[error("there is no {ANSWERS_FILE}")]
    NoList,
    #[error("{name} can't be confirmed: {why}")]
    Unusable { name: String, why: String },
    #[error("{0} has changed since it was shown: read it again")]
    Changed(String),
    #[error("no program {0} is confirmed")]
    NotConfirmed(String),
    #[error("what was confirmed of {0} was changed in the daemon's database: confirm it again")]
    Altered(String),
    #[error(transparent)]
    NotPaired(#[from] NotPaired),
    #[error("{0} is running already")]
    Running(String),
    #[error("{0} isn't a program")]
    NotAProgram(String),
    #[error("the daemon is stopping")]
    Stopping,
    #[error("{0}")]
    Internal(String),
}

fn internal(err: impl std::fmt::Display) -> ProgramError {
    ProgramError::Internal(err.to_string())
}

fn of_the_store(err: bazhen_store::ProgramError) -> ProgramError {
    match err {
        bazhen_store::ProgramError::NotConfirmed(name) => ProgramError::NotConfirmed(name),
        // Revoked since the gate let it through.
        bazhen_store::ProgramError::NotPaired(_) => NotPaired.into(),
        err => internal(err),
    }
}

/// Where the daemon keeps and runs programs.
#[derive(Clone, Default)]
pub(crate) struct World {
    /// The user's home, which `~/` in a program's path is.
    pub(crate) home: PathBuf,
    /// The config directory, where `answers.toml` is; none, and there is no such file.
    pub(crate) config: Option<PathBuf>,
    /// The folder the copies are kept in.
    pub(crate) folder: PathBuf,
    pub(crate) uid: u32,
    /// The environment captured for agents, of which a program is given [`KEPT`].
    pub(crate) env: Env,
    /// The first of the outside addresses, which a link a program is given leads to.
    pub(crate) origin: Option<String>,
    /// The table of `answers.toml` a layer reads.
    pub(crate) asked: Option<AskTable>,
    pub(crate) tracker: TaskTracker,
    pub(crate) stop: CancellationToken,
}

/// A confirmed program's copy, and whether it had to be written just now.
struct Copied {
    path: PathBuf,
    written: bool,
}

/// A file as it was last read for the view: its signature, and its text's hash or why it can't be
/// confirmed.
type LastRead = (String, Result<String, String>);

#[derive(Default)]
pub(crate) struct Programs {
    named: NamedPrograms,
    world: World,
    read: Mutex<BTreeMap<String, LastRead>>,
    /// Held while a copy is written.
    writing: Mutex<()>,
    /// Each name's turn to run: one run of each at a time.
    turns: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

/// By the names it holds: the environment may hold a secret of the user's.
impl std::fmt::Debug for Programs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Programs")
            .field("named", &self.named.named.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

/// What a device confirms of `name`: every byte that decides what runs. No name or path holds a
/// NUL, so no two read alike.
fn digest(name: &str, of: &ProgramText) -> String {
    sha256_hex(&format!(
        "{name}\0{}\0{}\0{}",
        of.file, of.time_limit_seconds, of.text
    ))
}

/// Whether the text the store holds isn't the one that was confirmed.
pub(crate) fn is_altered(confirmed: &Confirmation) -> bool {
    sha256_hex(&confirmed.text) != confirmed.sha256
}

fn text_of(confirmed: Confirmation, asked: Option<&AskTable>) -> ProgramText {
    ProgramText {
        means: means(&confirmed.name, &confirmed.text, asked),
        file: confirmed.file,
        time_limit_seconds: confirmed.time_limit_seconds,
        text: confirmed.text,
    }
}

/// What the `text` of `name` means in words, where it is a list of who is asked that can be used.
fn means(name: &str, text: &str, asked: Option<&AskTable>) -> Option<String> {
    if name != ANSWERS_FILE {
        return None;
    }
    let answers = parse_answers(text.as_bytes(), asked).ok()?;
    Some(answers.in_words(asked))
}

/// Who is asked while `held` is what was confirmed of `answers.toml`, with the table `asked` a layer
/// reads: as with no file where nothing is, or what is there can't be used.
pub(crate) fn asks_by(held: Option<&Confirmation>, asked: Option<&AskTable>) -> Answers {
    held.filter(|held| !is_altered(held))
        .and_then(|held| parse_answers(held.text.as_bytes(), asked).ok())
        .unwrap_or_default()
}

/// Whom a permission request that opens now is asked of. What was confirmed can't always be read,
/// and the request opens all the same, as with no file.
pub(crate) async fn asks(store: &Writer, asked: Option<&AskTable>) -> Asks {
    let held = store
        .run(|store| store.reads().program_in_force(ANSWERS_FILE))
        .await
        .map_err(|err| err.to_string())
        .and_then(|held| held.map_err(|err| err.to_string()));
    match held {
        Ok(held) => asks_by(held.as_ref(), asked).permissions,
        Err(why) => {
            tracing::warn!("bazhen: can't read who is asked, so the default holds: {why}");
            Asks::default()
        }
    }
}

/// Whether `c` would show nothing, or an odd space, to the person who reads a program or its path: a
/// script may hold it as a name or a word.
pub(crate) fn hidden(c: char) -> bool {
    unprintable(c)
        || (c.is_whitespace() && !c.is_ascii())
        // A blank braille cell, then `\p{Default_Ignorable_Code_Point}`, as of Unicode 16.
        || matches!(c as u32,
            0x2800 | 0xad | 0x34f | 0x61c | 0x115f..=0x1160 | 0x17b4..=0x17b5 | 0x180b..=0x180f
            | 0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x206f | 0x3164 | 0xfe00..=0xfe0f
            | 0xfeff | 0xffa0 | 0xfff0..=0xfff8 | 0x1bca0..=0x1bca3 | 0x1d173..=0x1d17a
            | 0xe0000..=0xe0fff)
}

/// Why what holds the hidden `c` can't be used.
pub(crate) fn holds_hidden(c: char) -> String {
    format!(
        "holds a character that doesn't show: U+{:04X}",
        u32::from(c)
    )
}

/// The text of what `name` names, at `path`, or why it can't be confirmed.
fn read_as(name: &str, path: &Path, asked: Option<&AskTable>) -> Result<String, String> {
    let text = read_text(path)?;
    if name == ANSWERS_FILE {
        parse_answers(text.as_bytes(), asked).map_err(|problem| problem.to_string())?;
    } else if !text.starts_with("#!") {
        return Err("it doesn't start with #! and what runs it".to_owned());
    }
    Ok(text)
}

/// The text of the file at `path`, or why it can't be confirmed: a person must be able to read all
/// of it.
fn read_text(path: &Path) -> Result<String, String> {
    let bytes = read_regular(path, PROGRAM_TEXT_MAX as u64).map_err(|unread| match unread {
        Unread::NotAFile => "it isn't a regular file".to_owned(),
        Unread::TooLarge { max } => format!("it is over {max} bytes"),
        Unread::Io(err) => format!("can't read it: {}", errno_name(&err)),
    })?;
    let text = String::from_utf8(bytes).map_err(|_| "it isn't UTF-8 text".to_owned())?;
    let found = (1..)
        .zip(text.split('\n'))
        .find_map(|(at, line): (u32, _)| {
            Some((at, line.chars().find(|&c| hidden(c) && c != '\t')?))
        });
    match found {
        Some((at, c)) => Err(format!("line {at} {}", holds_hidden(c))),
        None => Ok(text),
    }
}

/// What tells that the file at `path` may have changed: by its change time, which an edit that sets
/// the modification time back still moves.
fn signature(path: &Path) -> String {
    match std::fs::metadata(path) {
        Ok(meta) => format!(
            "{}:{}:{}:{}:{}",
            meta.dev(),
            meta.ino(),
            meta.len(),
            meta.ctime(),
            meta.ctime_nsec()
        ),
        Err(err) => format!("error:{}", errno_name(&err)),
    }
}

fn is_there(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Removes what is at `path`, with the folders in it that can't be written.
fn clear(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
        Ok(meta) if meta.is_dir() => {
            std::fs::set_permissions(path, Permissions::from_mode(0o700))?;
            for entry in std::fs::read_dir(path)? {
                clear(&entry?.path())?;
            }
            std::fs::remove_dir(path)
        }
        Ok(_) => std::fs::remove_file(path),
    }
}

/// How a run `ran`, given `limit`, ended.
fn answer(limit: Duration, ran: Result<Ran, bazhen_host_guard::Error>) -> TryProgramResponse {
    let past = format!("it didn't end within {} seconds", limit.as_secs());
    let ran = match ran {
        Ok(ran) => ran,
        Err(err) => {
            return TryProgramResponse {
                exit_code: None,
                problem: Some(format!("{past}, and couldn't be ended: {err}")),
                stdout: String::new(),
                stderr: String::new(),
            };
        }
    };
    let (stdout, stderr) = ran.text();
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
    TryProgramResponse {
        exit_code,
        problem,
        stdout,
        stderr,
    }
}

/// What one run of a program at a time holds.
pub(crate) type Turn = tokio::sync::OwnedMutexGuard<()>;

impl Programs {
    pub(crate) fn new(named: NamedPrograms, mut world: World) -> Self {
        world.env.retain(|name, _| {
            name.to_str().is_some_and(|name| {
                KEPT.contains(&name) || KEPT_PREFIXES.iter().any(|kept| name.starts_with(kept))
            })
        });
        Self {
            named,
            world,
            ..Self::default()
        }
    }

    /// What is wrong with `[programs]` itself.
    pub(crate) fn problem(&self) -> Option<&String> {
        self.named.problem.as_ref()
    }

    /// What can be confirmed by each name, or why it can't: the programs, and `answers.toml` while
    /// it is there.
    pub(crate) fn entries(&self) -> BTreeMap<String, Result<NamedProgram, String>> {
        let mut entries = self.named.named.clone();
        if let Some(list) = self.world.config.as_deref().and_then(|at| self.list(at)) {
            entries.insert(ANSWERS_FILE.to_owned(), list);
        }
        entries
    }

    /// The `answers.toml` in the config directory `config`, if there is one, or why none can be
    /// used: a project's own would do nothing yet.
    fn list(&self, config: &Path) -> Option<Result<NamedProgram, String>> {
        let projects = std::fs::read_dir(config.join("projects"));
        let mut own: Vec<_> = projects
            .into_iter()
            .flatten()
            .flatten()
            .filter(|project| is_there(&project.path().join(ANSWERS_FILE)))
            .map(|project| shown(None, &project.file_name().to_string_lossy()))
            .collect();
        own.sort();
        if let Some(project) = own.first() {
            return Some(Err(format!(
                "projects/{project}/{ANSWERS_FILE}: a project can't have its own yet"
            )));
        }
        is_there(&config.join(ANSWERS_FILE)).then(|| {
            let file = self.list_file();
            Ok(NamedProgram {
                file: file.ok_or_else(|| "its path isn't UTF-8".to_owned())?,
                time_limit_seconds: 0,
            })
        })
    }

    /// The path of `answers.toml`, whether or not it is there, under the user's home as `~/`.
    pub(crate) fn list_file(&self) -> Option<String> {
        let path = self.world.config.as_ref()?.join(ANSWERS_FILE);
        let path = path.to_str()?;
        let home = self.world.home.to_str().filter(|home| !home.is_empty());
        let under = home
            .and_then(|home| path.strip_prefix(home))
            .and_then(|under| under.strip_prefix('/'));
        Some(under.map_or_else(|| path.to_owned(), |under| format!("~/{under}")))
    }

    fn path_of(&self, file: &str) -> PathBuf {
        match file.strip_prefix("~/") {
            Some(under) => self.world.home.join(under),
            None => PathBuf::from(file),
        }
    }

    /// The table of `answers.toml` a layer reads.
    pub(crate) const fn asked(&self) -> Option<&AskTable> {
        self.world.asked.as_ref()
    }

    /// The hash of the text `program` holds now, or why it can't be confirmed; the file is read
    /// again only if it changed.
    pub(crate) fn sha256_now(&self, name: &str, program: &NamedProgram) -> Result<String, String> {
        let path = self.path_of(&program.file);
        let signature = signature(&path);
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((seen, now)) = read.get(name)
            && *seen == signature
        {
            return now.clone();
        }
        let now = read_as(name, &path, self.asked()).map(|text| sha256_hex(&text));
        read.insert(name.to_owned(), (signature, now.clone()));
        now
    }

    /// The program `name` as it is now, its file read afresh.
    fn now(&self, name: &str) -> Result<ProgramText, ProgramError> {
        let unusable = |why: String| ProgramError::Unusable {
            name: name.to_owned(),
            why,
        };
        let program = self
            .entries()
            .remove(name)
            .ok_or_else(|| match name {
                ANSWERS_FILE => ProgramError::NoList,
                _ => ProgramError::Unknown(name.to_owned()),
            })?
            .map_err(unusable)?;
        let text = read_as(name, &self.path_of(&program.file), self.asked()).map_err(unusable)?;
        Ok(ProgramText {
            means: means(name, &text, self.asked()),
            file: program.file,
            time_limit_seconds: program.time_limit_seconds,
            text,
        })
    }

    /// Runs `work`, which blocks, off the runtime.
    async fn blocking<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Self) -> Result<T, ProgramError> + Send + 'static,
    ) -> Result<T, ProgramError> {
        let programs = Arc::clone(self);
        tokio::task::spawn_blocking(move || work(&programs))
            .await
            .map_err(|err| internal(crate::joined::said(&err)))?
    }

    /// What runs as `name`, if anything does.
    async fn in_force(
        self: &Arc<Self>,
        store: &Writer,
        name: String,
    ) -> Result<Option<Confirmation>, ProgramError> {
        let store = store.clone();
        self.blocking(move |_| {
            let reader = store.reader().map_err(internal)?;
            reader.reads().program_in_force(&name).map_err(internal)
        })
        .await
    }

    /// What confirming `name` now would confirm, beside what runs until then. A text changed in the
    /// database isn't shown as confirmed: it doesn't run, and all of what is there now is to be read.
    pub(crate) async fn offer(
        self: &Arc<Self>,
        store: &Writer,
        name: String,
    ) -> Result<ProgramOffer, ProgramError> {
        let held = self.in_force(store, name.clone()).await?;
        let altered = held.as_ref().is_some_and(is_altered);
        self.blocking(move |programs| {
            let confirmed = held
                .filter(|_| !altered)
                .map(|held| text_of(held, programs.asked()));
            let now = programs.now(&name)?;
            Ok(ProgramOffer {
                digest: digest(&name, &now),
                name,
                now,
                confirmed,
                altered,
            })
        })
        .await
    }

    /// Confirms `name` from `device`, if it is still what the offer of `shown` showed. The bytes
    /// held to it are the ones copied and recorded: the file is read once.
    pub(crate) async fn confirm(
        self: &Arc<Self>,
        store: &Writer,
        name: String,
        shown: String,
        device: DeviceId,
    ) -> Result<(), ProgramError> {
        let confirmed = self
            .blocking(move |programs| {
                let now = programs.now(&name)?;
                if digest(&name, &now) != shown {
                    return Err(ProgramError::Changed(name));
                }
                let confirmed = Confirmation {
                    name,
                    file: now.file,
                    time_limit_seconds: now.time_limit_seconds,
                    sha256: sha256_hex(&now.text),
                    text: now.text,
                };
                // Before the row, so no row is ever without its copy.
                if confirmed.name != ANSWERS_FILE {
                    programs.copy(&confirmed)?;
                }
                Ok(confirmed)
            })
            .await?;
        store
            .run(move |store| store.confirm_program(&confirmed, &device))
            .await
            .map_err(internal)?
            .map_err(of_the_store)
    }

    /// Starts `name` no more until it is confirmed again. A run under way ends within its limit.
    pub(crate) async fn stop(
        self: &Arc<Self>,
        store: &Writer,
        name: String,
        device: DeviceId,
    ) -> Result<(), ProgramError> {
        store
            .run(move |store| store.stop_program(&name, &device))
            .await
            .map_err(internal)?
            .map_err(of_the_store)
    }

    /// Switches the approver on from `on_from`, or off where there is none.
    pub(crate) async fn switch_approver(
        &self,
        store: &Writer,
        on_from: Option<DeviceId>,
    ) -> Result<(), ProgramError> {
        store
            .run(move |store| store.switch_approver(on_from.as_ref()))
            .await
            .map_err(internal)?
            .map_err(of_the_store)
    }

    /// Runs the confirmed copy of `name` once, unless it is running: the alert and the approver
    /// with a sample on its stdin, any other with no input. The run is a task of its own, so a phone that goes away
    /// doesn't end it, and the daemon's stop does.
    pub(crate) async fn try_now(
        self: &Arc<Self>,
        store: &Writer,
        name: String,
    ) -> Result<TryProgramResponse, ProgramError> {
        if name == ANSWERS_FILE {
            return Err(ProgramError::NotAProgram(name));
        }
        let turn = self
            .turn(&name)
            .try_lock_owned()
            .map_err(|_| ProgramError::Running(name.clone()))?;
        let input = crate::alert::sample(&name, self.world.origin.as_deref());
        let (programs, store) = (Arc::clone(self), store.clone());
        self.world
            .tracker
            .spawn(async move {
                let _turn = turn;
                tokio::select! {
                    ran = programs.run(&store, name, input.as_bytes()) => ran,
                    () = programs.world.stop.cancelled() => Err(ProgramError::Stopping),
                }
            })
            .await
            .map_err(|err| internal(crate::joined::ended(&err)))?
    }

    /// The turn to run `name`, which one run at a time holds.
    fn turn(&self, name: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(turns.entry(name.to_owned()).or_default())
    }

    /// The turn to run `name`, once a run of it under way has ended.
    pub(crate) async fn next_turn(&self, name: &str) -> Turn {
        self.turn(name).lock_owned().await
    }

    /// Runs the confirmed copy of `name` once with `words` on its stdin, for who holds its `_turn`.
    /// Dropping what this answers ends the run.
    pub(crate) async fn run_in_turn(
        self: &Arc<Self>,
        store: &Writer,
        name: &str,
        words: &str,
        _turn: Turn,
    ) -> Result<TryProgramResponse, ProgramError> {
        self.run(store, name.to_owned(), words.as_bytes()).await
    }

    /// Runs the confirmed copy of `name` once with `words` on its stdin, beside any other run of it.
    /// Dropping what this answers ends the run.
    pub(crate) async fn run_beside(
        self: &Arc<Self>,
        store: &Writer,
        name: &str,
        words: &str,
    ) -> Result<TryProgramResponse, ProgramError> {
        self.run(store, name.to_owned(), words.as_bytes()).await
    }

    /// Runs the confirmed copy of `name` with `input` on its stdin.
    async fn run(
        self: &Arc<Self>,
        store: &Writer,
        name: String,
        input: &[u8],
    ) -> Result<TryProgramResponse, ProgramError> {
        let confirmed = self
            .in_force(store, name.clone())
            .await?
            .ok_or(ProgramError::NotConfirmed(name))?;
        let limit = Duration::from_secs(confirmed.time_limit_seconds.into());
        let copy = self.ready(store, confirmed.clone()).await?;
        let start = || {
            let mut command = Command::new(&copy.path);
            // Not the copy's folder: what a run wrote there would go at the next one's start.
            command.env_clear().envs(&self.world.env).current_dir("/");
            run_fed(command, input, OUTPUT_MAX, limit)
        };
        let mut ran = start().await;
        if matches!(&ran, Ok(Ran { ended: Ended::Unstarted(err), .. })
            if err.kind() == ErrorKind::ExecutableFileBusy)
        {
            tokio::time::sleep(BUSY).await;
            self.ready(store, confirmed).await?;
            ran = start().await;
        }
        Ok(answer(limit, ran))
    }

    /// The copy of what was `confirmed`, if that is whole and still in force once the copy is
    /// ready: a stop that came meanwhile holds.
    async fn ready(
        self: &Arc<Self>,
        store: &Writer,
        confirmed: Confirmation,
    ) -> Result<Copied, ProgramError> {
        if is_altered(&confirmed) {
            return Err(ProgramError::Altered(confirmed.name));
        }
        let (name, meant) = (confirmed.name.clone(), confirmed.clone());
        let copy = self
            .blocking(move |programs| {
                let copy = programs.copy(&confirmed)?;
                if copy.written {
                    tracing::warn!(
                        "bazhen: the copy of the program {} was gone or changed, and was written \
                         again as it was confirmed",
                        confirmed.name
                    );
                }
                Ok(copy)
            })
            .await?;
        match self.in_force(store, name.clone()).await? {
            Some(now) if now == meant => Ok(copy),
            Some(_) => Err(ProgramError::Changed(name)),
            None => Err(ProgramError::NotConfirmed(name)),
        }
    }

    /// The copy of what was `confirmed`, alone in its folder, and written unless it is there and
    /// holds the confirmed text: one that does stays, as a run of it may be under way.
    fn copy(&self, confirmed: &Confirmation) -> Result<Copied, ProgramError> {
        let folder = self
            .world
            .folder
            .join(digest(&confirmed.name, &text_of(confirmed.clone(), None)));
        // The copy keeps the file's name: an interpreter may choose by its extension.
        let name = Path::new(&confirmed.file)
            .file_name()
            .ok_or_else(|| internal("a confirmed program's path names no file"))?;
        let path = folder.join(name);
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if self.holds(&folder, &path, &confirmed.text) {
            clear_beside(&folder, &path).map_err(|err| {
                internal(format!(
                    "can't clear the folder of {}: {err}",
                    confirmed.name
                ))
            })?;
            return Ok(Copied {
                path,
                written: false,
            });
        }
        ensure_private_dir(&self.world.folder, self.world.uid).map_err(internal)?;
        write_copy(&folder, &path, &confirmed.text)
            .map_err(|err| internal(format!("can't copy {}: {err}", confirmed.name)))?;
        if !self.holds(&folder, &path, &confirmed.text) {
            return Err(internal(format!(
                "the copy of {} isn't what was confirmed",
                confirmed.name
            )));
        }
        Ok(Copied {
            path,
            written: true,
        })
    }

    /// Whether `copy`, in `folder`, is `text` and can't be written.
    fn holds(&self, folder: &Path, copy: &Path, text: &str) -> bool {
        let kept = |path: &Path, is: fn(&std::fs::Metadata) -> bool, mode: u32| {
            std::fs::symlink_metadata(path).is_ok_and(|meta| {
                is(&meta) && meta.uid() == self.world.uid && meta.mode() & 0o7777 == mode
            })
        };
        kept(folder, std::fs::Metadata::is_dir, 0o700)
            && kept(copy, std::fs::Metadata::is_file, 0o500)
            && read_regular(copy, PROGRAM_TEXT_MAX as u64)
                .is_ok_and(|bytes| bytes == text.as_bytes())
    }
}

/// Removes what a run, or anything else, left in `folder` beside `copy`.
fn clear_beside(folder: &Path, copy: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path != copy {
            clear(&path)?;
        }
    }
    Ok(())
}

/// Puts `text` at `copy`, alone in `folder`, in place of whatever is there. A crash midway leaves
/// a folder that doesn't hold up, which the next run writes again.
fn write_copy(folder: &Path, copy: &Path, text: &str) -> std::io::Result<()> {
    clear(folder)?;
    std::fs::DirBuilder::new().mode(0o700).create(folder)?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o500)
        .open(copy)?;
    file.write_all(text.as_bytes())?;
    file.set_permissions(Permissions::from_mode(0o500))?;
    std::fs::set_permissions(folder, Permissions::from_mode(0o700))
}

#[cfg(test)]
mod tests;
