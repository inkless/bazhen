//! `bazhen update`: looks for a newer Bazhen, gets it, asks, and restarts into it. All that can be known
//! beforehand is asked of the new version's own program while the old one runs on. From the stop on a
//! second process does the work (`second`), as with `bazhen restart`, and goes back to the old version
//! where the new one doesn't start. What a package manager installed, that one updates.

pub(crate) mod rollback;
mod second;

use std::io::{self, IsTerminal as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use bazhen_client::layout::{Layout, program};
use bazhen_client::paths as homes;
use bazhen_install::download::latest;
use bazhen_install::lasting::lasting;
use bazhen_install::places::{Places, is_version};
use bazhen_install::put::{Ended, Install, Update, last_update};
use bazhen_install::release::{Source, this_system};
use bazhen_install::who;
use bazhen_protocol::daemon::{DaemonStarted, DatabaseFit, InstalledBy};
use bazhen_protocol::latest::{Latest, Released};
use bazhen_protocol::updates::NewerVersion;

use crate::Exit;
use crate::absent::{Presence, presence};
use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::daemon_verbs::DAEMON_BIN;
use crate::fmt::printable;
use crate::install::{UNCHANGED, is_anothers, keeper, refused};
use crate::out::Out;
use crate::paths::Socket;
use crate::restart::{self, Halt, POLL, Read, Settings};
use crate::service::{Service, answering, settings_hold};

pub(crate) const UPDATE_USAGE: &str = "usage: bazhen update [--yes]
update looks for a newer Bazhen, gets it, and asks before it restarts Bazhen; agents and shells run on.
--yes answers that. If the new version doesn't start, the one you had runs again. What Homebrew, npm or
Cargo installed, it updates with their command. Only a person can run it, not an agent.";

/// The word by which the first process starts the second, before the version.
const ON: &str = "run";
/// The same where the second is to finish the way back from that version.
const BACK: &str = "back";
/// How long the first process waits for the second before it leaves it to itself.
const WATCHED: Duration = Duration::from_mins(2);
const RELEASES: &str = "https://github.com/inkless/bazhen/releases";
const NO_TERMINAL: &str = "This asks before it restarts Bazhen, and there is no terminal to ask in. \
     Nothing was changed. To go without asking: --yes";

/// Whether `word`, after `update`, is the first process's to the second.
pub(crate) fn is_second(word: &str) -> bool {
    [ON, BACK].contains(&word)
}

pub(crate) fn run(
    v: &Parsed,
    version: &str,
    socket: &Socket,
    daemon: &Daemon,
    inputs: &homes::Inputs,
    out: &mut Out,
) -> Result<Exit, Failed> {
    if let Some(refusal) = refused(daemon)? {
        out.err(&refusal);
        return Ok(Exit::Failed);
    }
    let layout = match program() {
        Ok(program) => Layout::of(&program),
        Err(why) => {
            out.err(&format!("bazhen can't find itself: {why}"));
            return Ok(Exit::Failed);
        }
    };
    if let Some(word) = v.word(1) {
        let to = v.word(2).filter(|to| is_version(to));
        let (Some(to), Some(places)) = (to, Places::around(layout.folder())) else {
            out.err(UPDATE_USAGE);
            return Ok(Exit::Usage);
        };
        if word == BACK {
            return Ok(second::finish(&places, to, daemon, inputs, out));
        }
        return second::run(&places, to, daemon, inputs, out);
    }
    let kept = match Kept::of(&layout) {
        Ok(kept) => kept,
        Err(why) => {
            out.err(&why);
            return Ok(Exit::Failed);
        }
    };
    let yes = v.has("yes");
    let asks = io::stdin().is_terminal() && io::stdout().is_terminal();
    if !yes && !asks {
        out.err(NO_TERMINAL);
        return Ok(Exit::Failed);
    }
    let first = First {
        kept,
        folder: layout.folder(),
        version,
        socket,
        daemon,
        inputs,
        yes,
    };
    first
        .done(out)
        .map_or_else(|halt| halt.said(out), Result::Ok)
}

/// Who keeps this install up to date.
enum Kept {
    /// Bazhen itself.
    Here(Places),
    By(InstalledBy, &'static str),
}

impl Kept {
    /// That of the install `layout` is of, or why `update` can do nothing for it.
    fn of(layout: &Layout) -> Result<Self, String> {
        let folder = layout.folder();
        let unknown = || {
            format!(
                "Who installed this Bazhen isn't known, so it can't be updated by itself. The newest is \
                 at {RELEASES}/latest"
            )
        };
        let Some(installed) = who::installed(layout) else {
            return Err(format!(
                "This Bazhen is built from a checkout, in {}. There: git pull, make build, bazhen \
                 restart",
                folder.display()
            ));
        };
        let by = installed.by.ok_or_else(unknown)?;
        if let Some(name) = keeper(by) {
            return Ok(Self::By(by, name));
        }
        if by == InstalledBy::Archive {
            return Err(
                "This Bazhen runs from the folder it was unpacked to. ./bazhen install puts it where \
                 bazhen update looks after it."
                    .to_owned(),
            );
        }
        let places = Places::around(folder).ok_or_else(unknown)?;
        is_anothers(&places.root).map_or(Ok(Self::Here(places)), Err)
    }
}

/// The Bazhen that runs, where it is of this install.
struct Running {
    version: String,
    settings: Settings,
}

/// The first process.
struct First<'a> {
    kept: Kept,
    /// Where this program is.
    folder: &'a Path,
    /// What this program says its version is.
    version: &'a str,
    socket: &'a Socket,
    daemon: &'a Daemon,
    inputs: &'a homes::Inputs,
    yes: bool,
}

impl First<'_> {
    fn done(&self, out: &mut Out) -> Result<Exit, Halt> {
        let runs = restart::running(self.socket, self.daemon, self.inputs)?;
        if runs.is_none()
            && let Kept::Here(places) = &self.kept
            && let Some(last) = cut_short(places, self.inputs)
        {
            return self.finished(&last, out);
        }
        let own = self.lasting(DAEMON_BIN);
        let (ours, another) = match runs {
            Some((version, started)) if is_started_by(&started, &own) => {
                let settings = restart::settings_of(&started, "update", self.socket, self.inputs)?;
                (Some(Running { version, settings }), None)
            }
            Some((_, started)) => (None, Some(started)),
            None => (None, None),
        };
        let installed = self.installed(&own, ours.as_ref())?;
        if let Some(runs) = ours.as_ref().filter(|runs| runs.version != installed) {
            return self.offer_installed(&installed, runs, &own, out);
        }
        let Some(this) = Released::parse(&installed) else {
            return Err(Halt::Said(format!(
                "Bazhen {} is a build between releases, which bazhen update leaves as it is. The \
                 releases are at {RELEASES}",
                printable(&installed)
            )));
        };
        let latest = latest(&Source::github()).map_err(|why| {
            Halt::Said(format!(
                "The newest version isn't known: {why}. {UNCHANGED}"
            ))
        })?;
        let newer = Released::parse(&latest.version).filter(|newest| newest.is_offered_to(this));
        let Some(to) = newer else {
            out.line(&format!("Bazhen {this} is the newest."));
            return Ok(Exit::Done);
        };
        match &self.kept {
            Kept::Here(places) => {
                let step = Step {
                    first: self,
                    places,
                    from: installed,
                    to: to.to_string(),
                };
                step.done(to, &latest, ours, another.as_ref(), out)
            }
            Kept::By(by, name) => {
                let command = NewerVersion::of(to, Some(*by)).command.unwrap_or_default();
                out.line(&format!(
                    "Bazhen {to} is here. You have {this}, installed by {name}."
                ));
                say_news(&latest, out);
                self.by_their_command(&command, name, &installed, ours.is_some(), out)
            }
        }
    }

    /// Asks, and has the second process finish the way back that the `last` update was on.
    fn finished(&self, last: &Update, out: &mut Out) -> Result<Exit, Halt> {
        let Update { from, to, .. } = last;
        out.line(&format!("The way back from {to} to {from} was cut short."));
        if !self.yes && !out.is_yes(&format!("Finish it, and start {from}? [Y/n] ")) {
            out.line(UNCHANGED);
            return Ok(Exit::Done);
        }
        let settings = Settings::here(self.inputs);
        restart::second(&["update", BACK, to], &settings, self.socket)
            .and_then(|mut second| second.status())
            .map(|status| restart::ended(status, "update", out))
            .map_err(|why| Halt::Said(format!("bazhen can't run itself: {why}. {UNCHANGED}")))
    }

    /// The path of the program `name` that lasts past an update.
    fn lasting(&self, name: &str) -> PathBuf {
        match &self.kept {
            Kept::Here(places) => places.in_use(name),
            Kept::By(..) => lasting(&self.folder.join(name)),
        }
    }

    /// The version that is installed: of our own by its folder's name, else as the program there says.
    fn installed(&self, own: &Path, ours: Option<&Running>) -> Result<String, Halt> {
        if let Kept::Here(places) = &self.kept {
            return Ok(places
                .version_in_use()
                .unwrap_or_else(|| self.version.to_owned()));
        }
        let here = Settings::here(self.inputs);
        let fits = restart::fits(own, ours.map_or(&here, |ours| &ours.settings));
        fits.map(|fits| fits.version)
            .map_err(|why| Halt::Said(format!("{}\n{UNCHANGED}", why.trim_end())))
    }

    /// Another version is installed than runs, as after a `brew upgrade` by hand: it offers the restart
    /// into that, and nothing else.
    fn offer_installed(
        &self,
        installed: &str,
        runs: &Running,
        own: &Path,
        out: &mut Out,
    ) -> Result<Exit, Halt> {
        let is_older = Released::parse(installed)
            .zip(Released::parse(&runs.version))
            .is_some_and(|(installed, runs)| installed < runs);
        let (now, then) = (printable(&runs.version), printable(installed));
        let theirs = |version: &str| match self.kept {
            Kept::By(InstalledBy::Npm, _) => Some(format!("npm install -g bazhen@{version}")),
            Kept::By(InstalledBy::Cargo, _) => Some(format!("cargo binstall bazhen@{version}")),
            _ => None,
        };
        if is_older {
            let fits = restart::fits(own, &runs.settings);
            if fits.is_ok_and(|fits| matches!(fits.database, Read::Known(DatabaseFit::TooNew))) {
                let keep = theirs(&now)
                    .map_or_else(String::new, |command| format!("\nTo keep {now}: {command}"));
                return Err(Halt::Said(format!(
                    "Bazhen {then} is installed, but {now} changed the database, and {then} can't open \
                     it. Nothing was changed; {now} runs on.{keep}\nTo go back all the same, and lose \
                     what was recorded since: bazhen docs upgrades"
                )));
            }
        }
        let newest = theirs("latest").filter(|_| is_older);
        let question = if is_older {
            out.line(&format!(
                "Bazhen {then} is installed, and {now}, which is newer, still runs."
            ));
            format!("Restart into {then}? [Y/n] ")
        } else {
            out.line(&format!(
                "Bazhen {then} is installed, and {now} still runs."
            ));
            "Restart now? [Y/n] ".to_owned()
        };
        if !self.yes && !out.is_yes(&question) {
            out.line(&format!("Not restarted; {now} runs on."));
            if let Some(command) = newest {
                out.line(&format!("To install the newest: {command}"));
            }
            return Ok(Exit::Done);
        }
        let exit = restart::restarted(self.socket, self.daemon, self.inputs, out)?;
        if let Some(command) = newest.filter(|_| exit.code() == 0) {
            out.line(&format!(
                "To install the newest: {command}, then bazhen restart"
            ));
        }
        Ok(exit)
    }

    /// Has the package manager `name` install the newer one by `command`, then the Bazhen that is there
    /// restart what `runs`.
    fn by_their_command(
        &self,
        command: &str,
        name: &str,
        installed: &str,
        runs: bool,
        out: &mut Out,
    ) -> Result<Exit, Halt> {
        // Before it runs, which may take this version's folder away.
        let (own, bazhen) = (self.lasting(DAEMON_BIN), self.lasting("bazhen"));
        let by_hand = |why: &str| {
            Halt::Said(format!(
                "{why} Run this yourself, then bazhen restart: {command}"
            ))
        };
        if !may_write(self.folder) {
            return Err(by_hand(&format!(
                "You may not write in {}.",
                self.folder.display()
            )));
        }
        out.line(&format!("This runs: {command}"));
        let question = if runs {
            "Go on, and restart Bazhen? [Y/n] "
        } else {
            "Go on? [Y/n] "
        };
        if !self.yes && !out.is_yes(question) {
            out.line(UNCHANGED);
            return Ok(Exit::Done);
        }
        let mut words = command.split(' ');
        let program = words.next().unwrap_or_default();
        let on = if runs {
            format!(" Bazhen {installed} runs on.")
        } else {
            String::new()
        };
        match Command::new(program).args(words).status() {
            Err(why) if why.kind() == io::ErrorKind::NotFound => {
                return Err(by_hand(&format!("{program} isn't found here.")));
            }
            Err(why) => return Err(Halt::Said(format!("{program} can't be run: {why}.{on}"))),
            Ok(status) if !status.success() => {
                let how = status.code().map_or_else(
                    || "was ended".to_owned(),
                    |code| format!("failed (exit {code})"),
                );
                return Err(Halt::Said(format!("{command} {how}.{on}")));
            }
            Ok(_) => {}
        }
        let now = self.installed(&own, None)?;
        if now == installed {
            // Node's version managers have a folder for each Node, and npm fills that of the one in use.
            let elsewhere = if matches!(self.kept, Kept::By(InstalledBy::Npm, _)) {
                ", or put it in the folder of another Node"
            } else {
                ""
            };
            out.line(&format!(
                "{name} has no newer one yet{elsewhere}. Nothing was restarted."
            ));
            return Ok(Exit::Done);
        }
        if !runs {
            out.line(&format!(
                "Bazhen {} is installed. It isn't running; bazhen start starts it.",
                printable(&now)
            ));
            return Ok(Exit::Done);
        }
        let mut restart = Command::new(bazhen);
        restart.arg("restart").stdin(Stdio::null());
        match restart.status() {
            Ok(status) => Ok(restart::ended(status, "restart", out)),
            Err(why) => Err(Halt::Said(format!(
                "The new bazhen can't be run: {why}.{on} Once that is put right: bazhen restart"
            ))),
        }
    }
}

/// An update of an install of our own, from one version to another.
struct Step<'a> {
    first: &'a First<'a>,
    places: &'a Places,
    from: String,
    to: String,
}

impl Step<'_> {
    fn done(
        &self,
        version: Released,
        latest: &Latest,
        ours: Option<Running>,
        another: Option<&DaemonStarted>,
        out: &mut Out,
    ) -> Result<Exit, Halt> {
        let Self { from, to, .. } = self;
        out.line(&format!("Bazhen {to} is here. You have {from}."));
        say_news(latest, out);
        let last = last_update(self.places).filter(|last| last.to == *to && !last.asked);
        match last.map(|last| (last.ended, last.answered)) {
            None | Some((Ended::Updated, _)) => {}
            Some((Ended::Begun, _)) => out.line("The last time it was cut short."),
            Some((_, true)) => {
                out.line("The last time it was tried it ended right after its start.");
            }
            Some((_, false)) => out.line("The last time it was tried it didn't start."),
        }
        let system = this_system().ok_or_else(|| {
            Halt::Said(format!(
                "There is no release for this kind of computer. {UNCHANGED}"
            ))
        })?;
        let said = |why: bazhen_install::Failed| Halt::Said(format!("{why}\n{UNCHANGED}"));
        let install = Install::begin(self.places).map_err(said)?;
        out.line("Getting it.");
        install
            .fetch(&Source::github(), version, system)
            .map_err(|why| Halt::Said(format!("{to} couldn't be got: {why}\n{UNCHANGED}")))?;
        if let Some(ours) = ours {
            // The question may wait for hours, and others may want to change the install meanwhile.
            drop(install);
            return self.restarted(&ours, out);
        }
        if another.is_none() {
            self.fits(&Settings::here(self.first.inputs), "")?;
        }
        install.turn(to).map_err(said)?;
        install.clear();
        let folder = another.and_then(|started| started.program.as_deref());
        let folder = folder.and_then(|program| Path::new(program).parent());
        out.line(&match (another, folder) {
            (None, _) => {
                format!("Bazhen {to} is in place. It isn't running; bazhen start starts it.")
            }
            (Some(_), folder) => format!(
                "{to} is in place. The Bazhen that runs is another one{}, and was left alone.",
                folder.map_or_else(String::new, |folder| format!(
                    ", in {}",
                    printable(&folder.to_string_lossy())
                ))
            ),
        });
        Ok(Exit::Done)
    }

    /// What the new version says of what is here, once nothing in it keeps that from starting with
    /// `settings`. `on` says that the old one runs on.
    fn fits(&self, settings: &Settings, on: &str) -> Result<restart::Fits, Halt> {
        let to = &self.to;
        let fits = self.says(settings, on)?;
        let halt = |why: String| Halt::Said(format!("{why} Nothing was changed{on}."));
        match &fits.database {
            Read::Known(DatabaseFit::New | DatabaseFit::Opens) => Ok(fits),
            Read::Known(DatabaseFit::Changes) => match self.short_of_room(settings) {
                Some(why) => Err(halt(why)),
                None => Ok(fits),
            },
            Read::Known(DatabaseFit::TooNew) => Err(halt(format!(
                "{to} can't open the database: a newer Bazhen changed it."
            ))),
            Read::Unknown(said) => Err(halt(format!(
                "{to} says of the database what {} doesn't know: {}.",
                self.from,
                printable(said)
            ))),
        }
    }

    /// The same, whatever it says of the database.
    fn says(&self, settings: &Settings, on: &str) -> Result<restart::Fits, Halt> {
        let to = &self.to;
        let own = self.places.root.join(to).join(DAEMON_BIN);
        let halt = |why: String| Halt::Said(format!("{} Nothing was changed{on}.", why.trim_end()));
        settings_hold(&own, |check| settings.give(check))
            .map_err(|why| halt(format!("{}\n{to} can't start with that.", why.trim_end())))?;
        let fits = restart::fits(&own, settings).map_err(|why| {
            halt(format!(
                "{}\n{to} can't tell whether it can go on with what is here.",
                why.trim_end()
            ))
        })?;
        let version = printable(&fits.version);
        if version != *to {
            return Err(halt(format!(
                "What came as {to} says that it is {version}."
            )));
        }
        Ok(fits)
    }

    /// Why there is no room for the new version to change the database with `settings`: it copies it first,
    /// and its changes may take as much again.
    fn short_of_room(&self, settings: &Settings) -> Option<String> {
        let (folder, bytes) = self.database(settings)?;
        let there = rustix::fs::statvfs(&folder).ok()?;
        let free = there.f_bavail.saturating_mul(there.f_frsize);
        let needed = bytes.saturating_mul(2);
        (free < needed).then(|| {
            format!(
                "{} needs about {} free in {} to change its database, and there is {}.",
                self.to,
                size(needed),
                folder.display(),
                size(free)
            )
        })
    }

    /// The folder that the database is in with `settings`, and how big it is.
    fn database(&self, settings: &Settings) -> Option<(PathBuf, u64)> {
        let homes = homes::resolve(&settings.inputs(self.first.inputs.uid)).ok()?;
        let folder = PathBuf::from(homes.data);
        let file = folder.join("bazhen.db").metadata().ok()?;
        Some((folder, file.len()))
    }

    /// What a restart into the new version would meet now, once nothing in it keeps that from starting.
    fn meets(&self, ours: &Running) -> Result<Meets, Halt> {
        let fits = self.fits(&ours.settings, &format!("; {} runs on", self.from))?;
        Ok(Meets {
            left: restart::left_behind(&fits, self.first.daemon),
            changes: matches!(fits.database, Read::Known(DatabaseFit::Changes)),
        })
    }

    /// Asks, and has the second process restart Bazhen into the new version, which is in place.
    fn restarted(&self, ours: &Running, out: &mut Out) -> Result<Exit, Halt> {
        let mut meets = self.meets(ours)?;
        loop {
            if !self.is_wanted(&meets, ours, out)? {
                out.line(&self.not_restarted());
                return Ok(Exit::Done);
            }
            // The question may have waited for hours.
            let now = self.meets(ours)?;
            if now == meets {
                break;
            }
            out.line("Meanwhile something changed here.");
            meets = now;
        }
        self.second(ours, out)
    }

    /// Says what the restart `meets`, and asks whether to go on with that.
    fn is_wanted(&self, meets: &Meets, ours: &Running, out: &mut Out) -> Result<bool, Halt> {
        let Self {
            from, to, first, ..
        } = self;
        match &meets.left {
            None => out.line(&format!(
                "The open terminals couldn't be looked at, so whether {to} can go on with them isn't \
                 known."
            )),
            Some(left) if left.is_empty() => {}
            Some(left) => {
                out.line(&format!(
                    "{to} can't go on with these terminals, and what runs in them would be lost:\n{}",
                    left.join("\n")
                ));
                if first.yes {
                    let why = format!("--yes doesn't answer that. Not restarted; {from} runs on.");
                    return Err(Halt::As(Exit::WouldLose, why));
                }
                if !out.is_yes_in_words("Restart all the same? [y/N] ") {
                    return Ok(false);
                }
            }
        }
        out.line(
            "Bazhen will stop and start again, which takes a moment. Agents and shells run on.",
        );
        if meets.changes {
            let database = self.database(&ours.settings);
            out.line(&format!(
                "It changes its database{} first, after a copy, which may take a minute or two.",
                database.map_or_else(String::new, |(_, bytes)| format!(" ({})", size(bytes)))
            ));
        }
        Ok(first.yes || out.is_yes("Restart now? [Y/n] "))
    }

    /// Has the second process do it, and watches it.
    fn second(&self, ours: &Running, out: &mut Out) -> Result<Exit, Halt> {
        let Self {
            from, to, first, ..
        } = self;
        restart::second(&["update", ON, to], &ours.settings, first.socket)
            .and_then(|mut second| second.spawn())
            .and_then(|second| {
                let holder = || {
                    let env = std::env::vars_os().collect();
                    let service = Service::of(&first.socket.path, first.inputs, env);
                    service.as_ref().and_then(Service::process)
                };
                let socket = Path::new(&first.socket.path);
                watched(
                    second,
                    WATCHED,
                    (from, to),
                    &|| held_by(socket, holder),
                    out,
                )
            })
            .map_err(|why| Halt::Said(format!("bazhen can't run itself: {why}. {UNCHANGED}")))
    }

    fn not_restarted(&self) -> String {
        format!(
            "Not restarted. {} is ready: run bazhen update again when it suits you.",
            self.to
        )
    }
}

/// What a restart into a new version meets, as far as a person is asked about it.
#[derive(PartialEq, Eq)]
struct Meets {
    /// The terminals it can't go on with; none where they couldn't be looked at.
    left: Option<Vec<String>>,
    /// Whether it changes the database first.
    changes: bool,
}

/// Ends as the `second` process does, which restarts from one version to another, or leaves it to itself
/// after `limit`, saying who is waited for as `held` does.
fn watched(
    mut second: Child,
    limit: Duration,
    (from, to): (&str, &str),
    held: &dyn Fn() -> Option<String>,
    out: &mut Out,
) -> io::Result<Exit> {
    let begun = Instant::now();
    while begun.elapsed() < limit {
        if let Some(status) = second.try_wait()? {
            return Ok(restart::ended(status, "update", out));
        }
        sleep(POLL);
    }
    let held = held().map_or_else(String::new, |held| format!(" {held}"));
    out.line(&format!(
        "{to} is still starting, as with a big database.{held} This goes on by itself, and goes back to \
         {from} if it fails. bazhen status says how it ended."
    ));
    Ok(Exit::Done)
}

/// Who holds the lock of the daemon on `socket` and doesn't answer: the process at the socket, or the
/// `service`'s, or whoever has the lock's file. None where nobody holds it.
fn held_by(socket: &Path, service: impl Fn() -> Option<u32>) -> Option<String> {
    if presence(socket) == Presence::Absent {
        return None;
    }
    let process = answering(&socket.to_string_lossy()).or_else(service);
    Some(process.map_or_else(
        || {
            let lock = homes::lock_of(socket);
            format!("A Bazhen holds {} and doesn't answer.", lock.display())
        },
        |process| format!("Process {process} still holds its lock and doesn't answer."),
    ))
}

/// Whether the Bazhen that was `started` runs from the program `own`, by the path that lasts.
fn is_started_by(started: &DaemonStarted, own: &Path) -> bool {
    started.program.as_deref().map(Path::new) == Some(own)
}

fn say_news(latest: &Latest, out: &mut Out) {
    for line in &latest.news {
        out.line(&format!("  {}", printable(line)));
    }
}

fn may_write(folder: &Path) -> bool {
    rustix::fs::access(folder, rustix::fs::Access::WRITE_OK).is_ok()
}

/// `bytes` as a person says it: `1.2 GB`, or `31 MB`.
fn size(bytes: u64) -> String {
    let tenths = bytes / 100_000_000;
    if tenths >= 10 {
        format!("{}.{} GB", tenths / 10, tenths % 10)
    } else {
        format!("{} MB", (bytes / 1_000_000).max(1))
    }
}

/// The way back that the last update of the install at `places` was on as it was cut short, where it is still
/// to be finished: the old version is the one in use, and can't open the database that is there.
fn cut_short(places: &Places, inputs: &homes::Inputs) -> Option<Update> {
    let last = last_update(places).filter(|last| last.ended == Ended::GoesBack)?;
    if places.version_in_use().as_deref() != Some(&last.from) {
        return None;
    }
    (!opens(&places.in_use(DAEMON_BIN), inputs)).then_some(last)
}

/// Whether the daemon's program `own` says that it can open the database that is there.
fn opens(own: &Path, inputs: &homes::Inputs) -> bool {
    let fits = restart::fits(own, &Settings::here(inputs));
    fits.is_ok_and(|fits| !matches!(fits.database, Read::Known(DatabaseFit::TooNew)))
}

/// What to say where no Bazhen runs and the way back of an update was cut short.
pub(crate) fn to_finish(daemon: &Daemon, inputs: &homes::Inputs) -> Option<String> {
    let last = cut_short(&own_places()?, inputs)?;
    let how = if daemon.may_be_for_an_agent() {
        "Only the person can finish it: ask them."
    } else if last.asked {
        "To finish it: bazhen rollback"
    } else {
        "To finish it: bazhen update"
    };
    Some(format!(
        "The way back from {} to {} was cut short. {how}",
        last.to, last.from
    ))
}

/// What `bazhen start` says of a version that isn't the one in use, and so isn't what starts.
pub(crate) fn not_in_use() -> Option<String> {
    let places = own_places()?;
    let program = program().ok()?;
    let own = program.parent()?.file_name()?.to_str()?;
    let in_use = places.version_in_use().filter(|in_use| in_use != own)?;
    Some(format!(
        "This is Bazhen {own}, but {in_use} is the one in use, and that is what starts."
    ))
}

/// Where the versions are of which this program is one.
fn own_places() -> Option<Places> {
    Places::around(Layout::of(&program().ok()?).folder())
}

/// What `status` and `doctor` say beside the version that runs, `running`: that another is installed, and
/// that the last update came to nothing. `version` is this program's own.
pub(crate) fn lines(daemon: &Daemon, version: &str, running: &str) -> Vec<String> {
    let Ok(program) = program() else {
        return Vec::new();
    };
    let layout = Layout::of(&program);
    if !layout.is_install() {
        return Vec::new();
    }
    let places = Places::around(layout.folder());
    let installed = places.as_ref().and_then(Places::version_in_use);
    let installed = installed.unwrap_or_else(|| version.to_owned());
    let own = places.as_ref().map_or_else(
        || lasting(&layout.folder().join(DAEMON_BIN)),
        |places| places.in_use(DAEMON_BIN),
    );
    let mut lines = Vec::new();
    let is_its = || {
        let started = daemon.get::<DaemonStarted>("/v1/daemon/started", CALL);
        started.is_ok_and(|started| is_started_by(&started, &own))
    };
    if installed != running && is_its() {
        lines.push(format!(
            "installed: {}, which the next start brings: bazhen restart",
            printable(&installed)
        ));
    }
    let last = places.as_ref().and_then(last_update);
    let last = last.filter(|last| last.ended != Ended::Updated && last.from == running);
    if let Some(last) = last.as_ref().filter(|last| last.asked) {
        let how = if daemon.may_be_for_an_agent() {
            "Only the person can have it again: ask them."
        } else {
            "To have it again: bazhen update"
        };
        lines.push(format!("went back from: {}. {how}", last.to));
    }
    if let Some(last) = last.filter(|last| !last.asked) {
        lines.push(match last.ended {
            Ended::Begun => {
                format!(
                    "last update: that to {} isn't finished, or was cut short",
                    last.to
                )
            }
            _ => format!(
                "last update: {}, so {} runs on",
                second::failed(&last.to, last.answered),
                last.from
            ),
        });
    }
    lines
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;
    use crate::testing::{Dir, hold};

    #[test]
    fn ends_as_the_second_process_does_and_leaves_one_that_is_slow_to_itself() {
        let watched = |script: &str, limit: Duration| {
            let second = Command::new("/bin/sh").args(["-c", script]).spawn();
            let mut out = Out::keeping();
            let held = || Some("Somebody holds it.".to_owned());
            let turn = ("0.1.0", "0.2.0");
            let exit = watched(second.unwrap(), limit, turn, &held, &mut out).unwrap();
            (exit, out.kept().unwrap_or_default().concat())
        };
        assert_eq!(
            watched("exit 3", Duration::from_secs(9)),
            (Exit::Code(3), String::new())
        );
        let (exit, said) = watched("exec sleep 2", Duration::from_millis(50));
        assert_eq!(exit, Exit::Done);
        let begins =
            "0.2.0 is still starting, as with a big database. Somebody holds it. This goes on";
        assert!(said.starts_with(begins), "{said}");
    }

    #[test]
    fn names_the_process_that_holds_the_lock_or_the_locks_file() {
        let dir = Dir::new("update-holder");
        let socket = dir.socket();
        assert_eq!(held_by(&socket, || Some(4711)), None, "nobody does");
        let _lock = hold(&socket);
        let process = |pid: u32| {
            Some(format!(
                "Process {pid} still holds its lock and doesn't answer."
            ))
        };
        let file = homes::lock_of(&socket);
        assert_eq!(
            held_by(&socket, || None),
            Some(format!(
                "A Bazhen holds {} and doesn't answer.",
                file.display()
            ))
        );
        assert_eq!(held_by(&socket, || Some(4711)), process(4711));
        let _at_it = UnixListener::bind(&socket).unwrap();
        assert_eq!(held_by(&socket, || None), process(std::process::id()));
    }

    #[test]
    fn says_a_size_as_a_person_does() {
        let sizes = [0, 31_400_000, 999_999_999, 1_000_000_000, 1_250_000_000];
        assert_eq!(
            sizes.map(size),
            ["1 MB", "31 MB", "999 MB", "1.0 GB", "1.2 GB"]
        );
    }
}
