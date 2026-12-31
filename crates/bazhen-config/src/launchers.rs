//! The launchers `config.toml` names: each a harness started through the user's own command. An
//! agent keeps its launcher's name, and each start looks up the command that name has now.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bazhen_harness::{ELSEWHERE, Harnesses, Launcher, LauncherFile, OwnProgram, own_program};
use bazhen_protocol::agents::{HarnessId, LauncherStarted, LaunchersResponse, ListedLauncher};
use bazhen_protocol::names::{Effort, LauncherName, ModelName};
use sha2::{Digest as _, Sha256};

use crate::config::{NamedLauncher, NamedLaunchers};
use crate::env::Env;
use crate::private_dir::ensure_private_dir;
use crate::search::Search;

/// Where a server whose address only its start says was last reached, kept over the daemon's own
/// restarts.
pub trait Kept: Send + Sync {
    fn read(&self) -> Option<String>;
    fn write(&self, address: &str);
}

/// A harness's own program that is nowhere on the `PATH` agents start with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unfound(OwnProgram);

impl Unfound {
    fn what(self) -> String {
        format!(
            "Bazhen can't find {}: it isn't installed, or isn't on the PATH agents get.",
            self.0.name
        )
    }

    /// What a person is told, with how it is found once it is there.
    pub(crate) fn to_person(self) -> String {
        format!(
            "{} Once `{}` runs in a new terminal of yours, restart Bazhen there: `bazhen restart`. \
             Agents and shells keep running.",
            self.what(),
            self.0.program
        )
    }

    /// What an agent is told, and what is kept for whoever reads it later. It names no command: an
    /// agent does what it reads, and the person's Bazhen isn't its to stop.
    pub fn to_agent(self) -> String {
        format!(
            "{} Bazhen has to be restarted before it finds `{}`. Only the person can do that: ask \
             them.",
            self.what(),
            self.0.program
        )
    }

    pub fn told(self, to_person: bool) -> String {
        if to_person {
            self.to_person()
        } else {
            self.to_agent()
        }
    }
}

/// Whether a person has started each launcher as it is now.
pub type Started = BTreeMap<LauncherName, LauncherStarted>;

/// Each launcher, or why no agent can be started through it.
pub struct Launchers {
    named: BTreeMap<LauncherName, Result<Ready, String>>,
    problem: Option<String>,
    /// Whether agents start through the login shell, whose own `PATH` finds a command.
    login: bool,
    /// Shared with those `config.toml` names later, which look commands up where these do.
    search: Arc<Mutex<Search>>,
    /// The folder of their files, and whose they are.
    files: (PathBuf, u32),
}

/// A daemon's whose `config.toml` names none.
impl Default for Launchers {
    fn default() -> Self {
        Self {
            named: BTreeMap::new(),
            problem: None,
            login: false,
            search: Arc::new(Mutex::new(Search::of(&Env::new()))),
            files: (PathBuf::new(), 0),
        }
    }
}

/// By its names alone: a command is the user's.
impl std::fmt::Debug for Launchers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Launchers")
            .field("named", &self.named.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

struct Ready {
    read: NamedLauncher,
    /// The folder of the files its harness reads.
    files: String,
}

/// A launcher an agent can be started through now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: LauncherName,
    pub launcher: Launcher,
    /// Of its name, tool and commands: what a person who starts it says yes to.
    pub digest: String,
    /// Whether its command finds a server on another computer, where its agents' sessions are.
    pub remote: bool,
    /// The model and the effort a new session starts on, where the launch names none.
    pub model: Option<ModelName>,
    pub(crate) effort: Option<Effort>,
}

impl Found {
    /// What a new session starts on: the `model` and `effort` its launch names, else the launcher's
    /// own, as [`starts_on`] says.
    pub fn starts_on(
        &self,
        model: Option<&ModelName>,
        effort: Option<&Effort>,
    ) -> (Option<ModelName>, Option<Effort>) {
        starts_on((self.model.as_ref(), self.effort.as_ref()), model, effort)
    }
}

/// What a new session starts on: the `model` and `effort` its launch names, else those of `own`,
/// which `config.toml` names for what it goes through. That effort was chosen for that model, so a
/// launch that names another goes without.
pub(crate) fn starts_on(
    own: (Option<&ModelName>, Option<&Effort>),
    model: Option<&ModelName>,
    effort: Option<&Effort>,
) -> (Option<ModelName>, Option<Effort>) {
    let is_own = model.is_none_or(|model| own.0 == Some(model));
    let effort = effort.or(own.1.filter(|_| is_own));
    (model.or(own.0).cloned(), effort.cloned())
}

/// What a person who starts launcher `name` says yes to, as one digest: its name, its tool and
/// each word of its commands, so that a change to any is another launcher. Its models, and the model
/// and effort its sessions start on, run nothing else.
fn digest(name: &LauncherName, of: &NamedLauncher) -> String {
    use std::fmt::Write as _;
    let mut hash = Sha256::new();
    for part in [name.as_str(), of.tool.as_str()]
        .into_iter()
        .chain(of.command.iter().map(String::as_str))
    {
        // No part holds a NUL: config.toml's are refused.
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    if let Some(connect) = &of.connect {
        // No text holds this byte, so no word of one command reads as one of the other.
        hash.update([0xff]);
        for word in connect {
            hash.update(word.as_bytes());
            hash.update([0]);
        }
    }
    hash.finalize().iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

impl Launchers {
    /// The launchers `read` names, over the harnesses served, each tool's files written under
    /// `dir`. `env` is what was captured for agents, and `login` whether they start through the
    /// login shell.
    pub fn new(
        read: &NamedLaunchers,
        harnesses: &Harnesses,
        env: &Env,
        login: bool,
        dir: &Path,
        uid: u32,
    ) -> Self {
        let none = Self {
            login,
            search: Arc::new(Mutex::new(Search::of(env))),
            files: (dir.to_owned(), uid),
            ..Self::default()
        };
        none.naming(read, harnesses)
    }

    /// Those `read` names in place of these.
    pub(crate) fn naming(&self, read: &NamedLaunchers, harnesses: &Harnesses) -> Self {
        let (dir, uid) = &self.files;
        let mut written: Vec<(HarnessId, Result<String, String>)> = Vec::new();
        let mut files = |tool: HarnessId| {
            if let Some((_, files)) = written.iter().find(|(id, _)| *id == tool) {
                return files.clone();
            }
            let files = files_of(tool, harnesses, dir, *uid);
            written.push((tool, files.clone()));
            files
        };
        let named = read
            .named
            .iter()
            .map(|(name, entry)| {
                let ready = entry
                    .clone()
                    .and_then(|read| files(read.tool).map(|files| Ready { read, files }));
                (name.clone(), ready)
            })
            .collect();
        Self {
            named,
            problem: read.problem.clone(),
            login: self.login,
            search: Arc::clone(&self.search),
            files: self.files.clone(),
        }
    }

    /// Each name whose entry isn't as it was `before`.
    pub(crate) fn changed(&self, before: &Self) -> Vec<LauncherName> {
        let entry = |of: &Self, name: &LauncherName| {
            let entry = of.named.get(name);
            entry.map(|entry| entry.as_ref().map(|ready| ready.read.clone()).ok())
        };
        let names: BTreeSet<_> = self.named.keys().chain(before.named.keys()).collect();
        let differs = |name: &&LauncherName| entry(self, name) != entry(before, name);
        names.into_iter().filter(differs).cloned().collect()
    }

    /// One named `name` that starts `tool` as `command` does, found wherever it is; none where
    /// `name` can't be a launcher's.
    #[cfg(feature = "testing")]
    #[must_use]
    pub fn one(name: &str, tool: HarnessId, command: &[&str]) -> Self {
        let read = NamedLauncher {
            tool,
            command: command.iter().map(|&word| word.to_owned()).collect(),
            models: Vec::new(),
            model: None,
            effort: None,
            remote: false,
            connect: None,
        };
        let ready = Ready {
            read,
            files: "/files".to_owned(),
        };
        Self {
            named: LauncherName::parse(name)
                .map(|name| (name, Ok(ready)))
                .into_iter()
                .collect(),
            login: true,
            ..Self::default()
        }
    }

    /// The same, its sessions on another computer, a new one there on `model`.
    #[cfg(feature = "testing")]
    #[must_use]
    pub fn remote(mut self, model: Option<&str>) -> Self {
        for ready in self.named.values_mut().flatten() {
            ready.read.remote = true;
        }
        self.on(model, None)
    }

    /// The same, the way there opened by `connect`.
    #[cfg(feature = "testing")]
    #[must_use]
    pub fn connecting(mut self, connect: &[&str]) -> Self {
        for ready in self.named.values_mut().flatten() {
            ready.read.connect = Some(connect.iter().map(|&word| word.to_owned()).collect());
        }
        self
    }

    /// The same, a new session on `model` at `effort`.
    #[cfg(feature = "testing")]
    #[must_use]
    pub fn on(mut self, model: Option<&str>, effort: Option<&str>) -> Self {
        for ready in self.named.values_mut().flatten() {
            ready.read.model = model.and_then(ModelName::parse);
            ready.read.effort = effort.and_then(Effort::parse);
        }
        self
    }

    /// The same, its command looked for on the `PATH` agents start with.
    #[cfg(feature = "testing")]
    #[must_use]
    pub fn on_path(self) -> Self {
        Self {
            login: false,
            ..self
        }
    }

    /// Looks commands up in `env` from now on, the agents' environment having been replaced.
    pub fn look_in(&self, env: &Env) {
        *self.search.lock().unwrap_or_else(PoisonError::into_inner) = Search::of(env);
    }

    /// Where the server of the launcher `name` is kept between the daemon's runs; none for one no
    /// agent can be started through.
    pub fn kept(&self, name: &LauncherName) -> Option<Box<dyn Kept>> {
        let ready = self.named.get(name)?.as_ref().ok()?;
        let (dir, uid) = &self.files;
        Some(Box::new(KeptServer {
            path: dir.join("servers").join(digest(name, &ready.read)),
            uid: *uid,
        }))
    }

    /// Whether a person has started each launcher that can be read as it is now, which `was_started`
    /// says of one by its name and its digest.
    ///
    /// # Errors
    ///
    /// What `was_started` fails with.
    pub fn started<E>(
        &self,
        was_started: impl Fn(&LauncherName, &str) -> Result<LauncherStarted, E>,
    ) -> Result<Started, E> {
        let read = self
            .named
            .iter()
            .filter_map(|(name, entry)| Some((name, entry.as_ref().ok()?)));
        read.map(|(name, ready)| {
            let started = was_started(name, &digest(name, &ready.read))?;
            Ok((name.clone(), started))
        })
        .collect()
    }

    /// Each launcher in `config.toml` by name, with why it can't start an agent now, if it can't,
    /// and what the file says of it, if that could be read.
    pub fn listed(&self, started: &Started) -> LaunchersResponse {
        let launchers = self.named.iter().map(|(name, entry)| {
            let (read, problem) = match entry {
                Ok(ready) => {
                    let missing = self.missing(&ready.read);
                    (
                        Some(&ready.read),
                        missing.map(|(program, why)| format!("{program} {why}")),
                    )
                }
                Err(why) => (None, Some(why.clone())),
            };
            ListedLauncher {
                name: name.clone(),
                harness: read.map(|read| read.tool),
                command: read.map_or_else(Vec::new, |read| read.command.clone()),
                connect: read.and_then(|read| read.connect.clone()),
                models: read.map_or_else(Vec::new, |read| read.models.clone()),
                model: read.and_then(|read| read.model.clone()),
                effort: read.and_then(|read| read.effort.clone()),
                remote: read.is_some_and(|read| read.remote),
                started: started.get(name).copied().unwrap_or(LauncherStarted::No),
                digest: read.map(|read| digest(name, read)),
                problem,
            }
        });
        LaunchersResponse {
            launchers: launchers.collect(),
            harnesses: Vec::new(),
            problem: self.problem.clone(),
            none_found: None,
        }
    }

    /// The launcher `name`, to start an agent on `tool` through, or why none can be, in words an
    /// agent may read: its command is a person's to see.
    ///
    /// # Errors
    ///
    /// Why none can be started: no launcher has that name, it starts another tool, or it
    /// can't be used as it is.
    pub fn find(&self, name: &LauncherName, tool: HarnessId) -> Result<Found, String> {
        let ready = match self.named.get(name) {
            Some(Ok(ready)) => ready,
            Some(Err(why)) => {
                return Err(format!(
                    "the launcher {name} in config.toml can't be used: {why}"
                ));
            }
            None => {
                return Err(format!(
                    "config.toml names no launcher {name}: add it there, then run `bazhen config apply`"
                ));
            }
        };
        if ready.read.tool != tool {
            return Err(format!(
                "the launcher {name} starts {}, not {}",
                ready.read.tool.as_str(),
                tool.as_str()
            ));
        }
        if let Some((_, why)) = self.missing(&ready.read) {
            return Err(format!(
                "the launcher {name} can't be used: its program {why} (`bazhen doctor` names it)"
            ));
        }
        Ok(Found {
            name: name.clone(),
            launcher: Launcher {
                name: name.as_str().to_owned(),
                command: ready.read.command.clone(),
                connect: ready.read.connect.clone(),
                files: ready.files.clone(),
            },
            digest: digest(name, &ready.read),
            remote: ready.read.remote,
            model: ready.read.model.clone(),
            effort: ready.read.effort.clone(),
        })
    }

    /// The launcher `name`, whose sessions are on another computer, or why it is none that can be
    /// looked at.
    ///
    /// # Errors
    ///
    /// Why it is none: no launcher has that name, or its sessions are on this computer.
    pub fn elsewhere(&self, name: &LauncherName) -> Result<Found, String> {
        if let Some(Ok(ready)) = self.named.get(name)
            && !ready.read.remote
        {
            return Err(format!(
                "the launcher {name} starts agents on this computer: bazhen agents sessions {} \
                 lists their past sessions",
                ready.read.tool.as_str()
            ));
        }
        self.find(name, ELSEWHERE)
    }

    /// `launcher`'s program and why it can't be found, if it can't. Only the login shell can say
    /// where it finds one named without its path.
    fn missing<'a>(&self, launcher: &'a NamedLauncher) -> Option<(&'a str, &'static str)> {
        let program = launcher.command.first()?;
        let whole = program.starts_with('/');
        if self.login && !whole {
            return None;
        }
        if self.search().find(program).is_some() {
            return None;
        }
        let why = if whole {
            "isn't a program that can run"
        } else {
            "isn't on the PATH agents start with"
        };
        Some((program, why))
    }

    /// Why an agent of `tool`, through no launcher, can't have started: its own program is nowhere
    /// on the `PATH` agents start with. None where it is there, or where only the login shell, or
    /// no `PATH`, can say.
    pub fn unfound(&self, tool: HarnessId) -> Option<Unfound> {
        let own = own_program(tool);
        let search = self.search();
        if self.login || !search.has_path() || search.find(own.program).is_some() {
            return None;
        }
        Some(Unfound(own))
    }

    /// Whether no agent can be started through anything: no harness's own program is found, as
    /// [`Self::unfound`] says, and `config.toml` names no launcher, not even one that can't be used.
    pub fn finds_none(&self) -> bool {
        self.named.is_empty()
            && self.problem.is_none()
            && HarnessId::ALL
                .iter()
                .all(|&tool| self.unfound(tool).is_some())
    }

    fn search(&self) -> Search {
        self.search
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Writes what a launcher of `tool` reads under `dir`: the folder it is in.
fn files_of(
    tool: HarnessId,
    harnesses: &Harnesses,
    dir: &Path,
    uid: u32,
) -> Result<String, String> {
    let files = harnesses
        .get(tool)
        .and_then(bazhen_harness::Harness::launcher_files)
        .ok_or_else(|| format!("{} can't be started through one yet", tool.as_str()))?;
    let folder = dir.join(tool.as_str());
    write_files(&folder, &files, uid)
        .map_err(|err| format!("the files it needs can't be written: {err}"))?;
    Ok(folder.to_string_lossy().into_owned())
}

/// Writes `files` in `folder`, private to `uid`, each renamed into place: an agent starting
/// meanwhile reads a whole one.
fn write_files(folder: &Path, files: &[LauncherFile], uid: u32) -> std::io::Result<()> {
    if let Some(parent) = folder.parent() {
        ensure_private_dir(parent, uid).map_err(std::io::Error::other)?;
    }
    ensure_private_dir(folder, uid).map_err(std::io::Error::other)?;
    for file in files {
        write_private(&folder.join(file.path), &file.text, uid)?;
    }
    Ok(())
}

/// Writes `text` at `path`, renamed into place, in a folder private to `uid`.
pub(crate) fn write_private(path: &Path, text: &str, uid: u32) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent, uid).map_err(std::io::Error::other)?;
    }
    let partial = PathBuf::from(format!("{}.tmp", path.display()));
    match std::fs::remove_file(&partial) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&partial)?
        .write_all(text.as_bytes())?;
    std::fs::rename(&partial, path)
}

/// The file that keeps where a launcher's server was last reached. It is named by the launcher's
/// digest, so one whose command changed never joins the server the old command started.
struct KeptServer {
    path: PathBuf,
    uid: u32,
}

impl Kept for KeptServer {
    fn read(&self) -> Option<String> {
        std::fs::read_to_string(&self.path).ok()
    }

    fn write(&self, address: &str) {
        if self.read().as_deref() == Some(address) {
            return;
        }
        if let Err(err) = write_private(&self.path, address, self.uid) {
            tracing::warn!(
                "bazhen: can't keep where a launcher's server is, so it is started again after a \
                 restart: {err}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use bazhen_protocol::names::ModelName;

    use super::*;
    use crate::testing::TempDir;

    const TOOL: HarnessId = HarnessId::ALL[0];
    const OTHER: HarnessId = HarnessId::ALL[1];

    struct World {
        dir: TempDir,
        read: NamedLaunchers,
        login: bool,
    }

    /// A machine whose `PATH` holds a `wrapper` that runs, and a `config.toml` naming `entries`.
    fn world(entries: &[(&str, Result<NamedLauncher, &str>)]) -> World {
        let dir = TempDir::new("launchers");
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        program(&bin.join("wrapper"));
        let named = entries
            .iter()
            .map(|(name, entry)| (named(name), entry.clone().map_err(str::to_owned)))
            .collect();
        World {
            dir,
            read: NamedLaunchers {
                named,
                problem: None,
            },
            login: false,
        }
    }

    fn named(name: &str) -> LauncherName {
        LauncherName::parse(name).unwrap()
    }

    fn program(path: &Path) {
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn env(dirs: &Path) -> Env {
        Env::from([("PATH".into(), dirs.as_os_str().to_owned())])
    }

    impl World {
        fn bin(&self) -> PathBuf {
            self.dir.path().join("bin")
        }

        fn launchers(&self) -> Launchers {
            let harnesses = crate::testing::harnesses_with(&self.read);
            Launchers::new(
                &self.read,
                &harnesses,
                &env(&self.bin()),
                self.login,
                &self.dir.path().join("state/launchers"),
                rustix::process::getuid().as_raw(),
            )
        }
    }

    fn entry(tool: HarnessId, command: &[&str]) -> NamedLauncher {
        NamedLauncher {
            tool,
            command: command.iter().map(|&word| word.to_owned()).collect(),
            models: Vec::new(),
            model: None,
            effort: None,
            remote: false,
            connect: None,
        }
    }

    fn why(launchers: &Launchers, name: &str, tool: HarnessId) -> String {
        let found = launchers.find(&named(name), tool);
        found.map_or_else(|why| why, |_| "found".to_owned())
    }

    #[test]
    fn finds_a_launcher_with_its_command_and_its_tools_files_written() {
        let world = world(&[("mine", Ok(entry(TOOL, &["wrapper", "claude"])))]);
        let found = world.launchers().find(&named("mine"), TOOL).unwrap();
        assert_eq!(found.launcher.command, ["wrapper", "claude"]);
        let hooks = Path::new(&found.launcher.files).join("hooks/hooks.json");
        let text = std::fs::read_to_string(&hooks).unwrap();
        assert!(text.contains("exec '/hook'"), "{text}");
        assert_eq!(
            std::fs::metadata(&hooks).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // Another start writes them again over the ones there.
        assert_eq!(world.launchers().find(&named("mine"), TOOL), Ok(found));
    }

    #[test]
    fn says_why_a_launcher_can_t_start_an_agent() {
        let world = world(&[
            ("bad", Err("its tool is one of \"x\"")),
            ("gone", Ok(entry(TOOL, &["nowhere"]))),
            ("mine", Ok(entry(TOOL, &["wrapper"]))),
            ("other", Ok(entry(OTHER, &["wrapper"]))),
            ("whole", Ok(entry(TOOL, &["/nowhere/wrapper"]))),
        ]);
        let launchers = world.launchers();
        assert_eq!(
            [
                why(&launchers, "bad", TOOL),
                why(&launchers, "gone", TOOL),
                why(&launchers, "mine", OTHER),
                why(&launchers, "none", TOOL),
                why(&launchers, "other", OTHER),
                why(&launchers, "whole", TOOL),
            ],
            [
                "the launcher bad in config.toml can't be used: its tool is one of \"x\"",
                "the launcher gone can't be used: its program isn't on the PATH agents start with \
                 (`bazhen doctor` names it)",
                "the launcher mine starts claude-code, not codex",
                "config.toml names no launcher none: add it there, then run `bazhen config apply`",
                "found",
                "the launcher whole can't be used: its program isn't a program that can run (`bazhen \
                 doctor` names it)",
            ]
        );
    }

    #[test]
    fn keeps_where_a_launchers_server_is_in_a_private_file_until_its_command_changes() {
        let mut world = world(&[
            ("bad", Err("it is a table")),
            ("mine", Ok(entry(OTHER, &["wrapper"]))),
        ]);
        let read = |launchers: &Launchers| launchers.kept(&named("mine")).unwrap().read();
        let before = read(&world.launchers());
        let launchers = world.launchers();
        launchers.kept(&named("mine")).unwrap().write("/w/a.sock");
        let kept = read(&world.launchers());
        let folder = world.dir.path().join("state/launchers/servers");
        let modes: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|file| file.unwrap().metadata().unwrap().permissions().mode() & 0o777)
            .collect();
        let none = launchers.kept(&named("bad")).is_none();
        world
            .read
            .named
            .insert(named("mine"), Ok(entry(OTHER, &["wrapper", "--new"])));
        assert_eq!(
            (before, kept, read(&world.launchers()), modes, none),
            (None, Some("/w/a.sock".to_owned()), None, vec![0o600], true)
        );
    }

    #[test]
    fn lists_each_launcher_read_with_the_digest_a_start_through_it_records() {
        let world = world(&[
            ("bad", Err("it is a table")),
            ("mine", Ok(entry(TOOL, &["wrapper", "claude"]))),
        ]);
        let launchers = world.launchers();
        let recorded = launchers.find(&named("mine"), TOOL).ok().unwrap().digest;
        let listed = launchers.listed(&Started::new()).launchers;
        let digests: Vec<_> = listed.into_iter().map(|l| l.digest).collect();
        assert_eq!(digests, [None, Some(recorded)]);
    }

    #[test]
    fn lists_every_launcher_with_what_is_wrong_with_it_now() {
        let mut world = world(&[
            ("bad", Err("it is a table")),
            ("gone", Ok(entry(TOOL, &["nowhere"]))),
            ("mine", Ok(entry(TOOL, &["wrapper", "claude"]))),
        ]);
        world.read.problem = Some("a name can't be used".to_owned());
        let started = [("mine", LauncherStarted::Changed)].map(|(name, s)| (named(name), s));
        let listed = world.launchers().listed(&started.into());
        assert_eq!(listed.problem.as_deref(), Some("a name can't be used"));
        let listed: Vec<_> = listed
            .launchers
            .iter()
            .map(|l| {
                (
                    l.name.as_str(),
                    l.harness,
                    l.command.len(),
                    l.started,
                    l.problem.as_deref(),
                )
            })
            .collect();
        let gone = "nowhere isn't on the PATH agents start with";
        assert_eq!(
            listed,
            [
                ("bad", None, 0, LauncherStarted::No, Some("it is a table")),
                ("gone", Some(TOOL), 1, LauncherStarted::No, Some(gone)),
                ("mine", Some(TOOL), 2, LauncherStarted::Changed, None),
            ]
        );
    }

    #[test]
    fn leaves_a_bare_name_to_the_login_shell_but_not_a_whole_path() {
        let mut world = world(&[
            ("gone", Ok(entry(TOOL, &["nowhere"]))),
            ("whole", Ok(entry(TOOL, &["/nowhere/wrapper"]))),
        ]);
        world.login = true;
        let launchers = world.launchers();
        assert!(launchers.find(&named("gone"), TOOL).is_ok());
        assert_eq!(
            why(&launchers, "whole", TOOL),
            "the launcher whole can't be used: its program isn't a program that can run (`bazhen \
             doctor` names it)"
        );
    }

    #[test]
    fn tells_a_person_how_a_missing_program_is_found_once_it_is_there_and_an_agent_to_ask_them() {
        let mut world = world(&[]);
        let unfound = |world: &World| {
            HarnessId::ALL.map(|tool| {
                let unfound = world.launchers().unfound(tool)?;
                Some([true, false].map(|to_person| unfound.told(to_person)))
            })
        };
        let says = |name: &str, program: &str| {
            let what = format!(
                "Bazhen can't find {name}: it isn't installed, or isn't on the PATH agents get."
            );
            Some([
                format!(
                    "{what} Once `{program}` runs in a new terminal of yours, restart Bazhen \
                     there: `bazhen restart`. Agents and shells keep running."
                ),
                format!(
                    "{what} Bazhen has to be restarted before it finds `{program}`. Only the \
                     person can do that: ask them."
                ),
            ])
        };
        let codex = says("Codex", "codex");
        let opencode = says("opencode", "opencode");
        assert_eq!(
            unfound(&world),
            [
                says("Claude Code", "claude"),
                codex.clone(),
                opencode.clone()
            ]
        );
        program(&world.bin().join("claude"));
        assert_eq!(unfound(&world), [None, codex, opencode]);
        world.login = true;
        assert_eq!(
            unfound(&world),
            [None, None, None],
            "only the login shell can say"
        );
    }

    #[test]
    fn says_no_program_is_missing_with_no_path_to_look_on() {
        assert_eq!(Launchers::default().unfound(HarnessId::Codex), None);
    }

    #[test]
    fn finds_none_only_where_every_harness_s_own_program_is_missing_and_no_launcher_is_named() {
        let finds_none = |world: &World| world.launchers().finds_none();
        let own = HarnessId::ALL.map(|tool| own_program(tool).program);
        let with_one = own.map(|name| {
            let world = world(&[]);
            program(&world.bin().join(name));
            (name, finds_none(&world))
        });
        assert_eq!(with_one, own.map(|name| (name, false)));
        assert!(finds_none(&world(&[])));

        let usable = world(&[("mine", Ok(entry(TOOL, &["wrapper"])))]);
        let broken = world(&[("bad", Err("it is a table"))]);
        let mut unread = world(&[]);
        unread.read.problem = Some("launchers is a table".to_owned());
        let mut login = world(&[]);
        login.login = true;
        assert_eq!(
            [&usable, &broken, &unread, &login].map(finds_none),
            [false; 4]
        );
        assert!(!Launchers::default().finds_none(), "with no PATH");
    }

    #[test]
    fn looks_for_the_command_in_the_environment_agents_were_last_given() {
        let world = world(&[("mine", Ok(entry(TOOL, &["elsewhere"])))]);
        let launchers = world.launchers();
        assert!(launchers.find(&named("mine"), TOOL).is_err());
        let later = world.dir.path().join("later");
        std::fs::create_dir(&later).unwrap();
        program(&later.join("elsewhere"));
        launchers.look_in(&env(&later));
        assert!(launchers.find(&named("mine"), TOOL).is_ok());
    }

    #[test]
    fn a_launchers_digest_changes_with_the_command_that_connects_and_with_which_word_is_whose() {
        let with = |look: &[&str], connect: Option<&[&str]>| NamedLauncher {
            connect: connect.map(|words| words.iter().map(|&word| word.to_owned()).collect()),
            ..entry(OTHER, look)
        };
        let digests: BTreeSet<_> = [
            with(&["way"], None),
            with(&["way"], Some(&["up"])),
            with(&["way"], Some(&["up", "now"])),
            with(&["way", "up"], None),
            with(&["way", "up"], Some(&["now"])),
            with(&["way", "", "up"], None),
        ]
        .iter()
        .map(|of| digest(&named("mine"), of))
        .collect();
        assert_eq!(digests.len(), 6);
    }

    #[test]
    fn lists_the_command_that_connects_and_gives_it_to_a_start() {
        let connects = NamedLauncher {
            connect: Some(vec!["up".to_owned(), "now".to_owned()]),
            ..entry(OTHER, &["wrapper"])
        };
        let world = world(&[
            ("always", Ok(entry(OTHER, &["wrapper"]))),
            ("mine", Ok(connects)),
        ]);
        let launchers = world.launchers();
        let listed = launchers.listed(&Started::new()).launchers;
        let listed: Vec<_> = listed.into_iter().map(|one| one.connect).collect();
        let up = Some(vec!["up".to_owned(), "now".to_owned()]);
        assert_eq!(listed, [None, up.clone()]);
        let found = launchers.find(&named("mine"), OTHER).ok().unwrap();
        assert_eq!(found.launcher.connect, up);
    }

    #[test]
    fn a_launchers_digest_changes_with_its_name_tool_or_command_and_not_its_models() {
        let mine = entry(TOOL, &["wrapper", "a b"]);
        let of = digest(&named("mine"), &mine);
        assert_eq!(of.len(), 64);
        let changed = [
            digest(&named("yours"), &mine),
            digest(&named("mine"), &entry(OTHER, &["wrapper", "a b"])),
            digest(&named("mine"), &entry(TOOL, &["wrapper", "a", "b"])),
            digest(&named("mine"), &entry(TOOL, &["wrapper"])),
        ];
        assert!(!changed.contains(&of));
        let models = NamedLauncher {
            models: vec![ModelName::parse("big").unwrap()],
            model: ModelName::parse("big"),
            effort: Effort::parse("high"),
            ..mine
        };
        assert_eq!(digest(&named("mine"), &models), of);
    }
}
