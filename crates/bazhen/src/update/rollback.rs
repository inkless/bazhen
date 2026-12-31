//! `bazhen rollback`: starts the version before the one that is installed. Where that can't open the
//! database, the copy from before the upgrade takes its place: this says what is lost by that, and what is
//! closed first. The version it leaves is asked for both, and tries beforehand to write what was taken away
//! since into the copy. From the closing on the second process does the work.

use std::io::{self, IsTerminal as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use bazhen_client::layout::{Layout, program};
use bazhen_client::paths as homes;
use bazhen_install::places::{Places, is_version};
use bazhen_install::put::{Install, before, left};
use bazhen_protocol::agents::StateSnapshot;
use bazhen_protocol::daemon::{DatabaseFit, InstalledBy};
use bazhen_protocol::ids::Id;
use serde::Deserialize;

use super::{DAEMON_BIN, First, Kept, NO_TERMINAL, RELEASES, Running, Step, cut_short, second};
use crate::Exit;
use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::fmt::printable;
use crate::install::{UNCHANGED, refused};
use crate::out::Out;
use crate::paths::Socket;
use crate::restart::{self, Halt, Read, Settings};

pub(crate) const ROLLBACK_USAGE: &str = "usage: bazhen rollback [--yes]
rollback starts the version before the one that is installed; agents and shells run on. Where the newer
one changed the database, the copy from before that takes its place: it says what is lost, and closes
what was opened since. --yes answers only where nothing is lost. Only a person can run it, not an agent.";

/// The word by which the first process starts the second, before the version, the copy and what to close.
const ON: &str = "run";
/// How many of the tasks that are lost are named.
const NAMED: usize = 3;

/// The most words `rollback` takes, `word` being the second.
pub(crate) fn most_words(word: Option<&str>) -> usize {
    if word == Some(ON) { 5 } else { 1 }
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
    if v.word(1).is_some() {
        let older = v.word(2).filter(|older| is_version(older));
        let (Some(older), Some(places)) = (older, Places::around(layout.folder())) else {
            out.err(ROLLBACK_USAGE);
            return Ok(Exit::Usage);
        };
        let copy = v.word(3).map(|copy| Agreed {
            copy: copy.into(),
            closed: v.word(4).map(|ids| ids.split(',').collect()),
        });
        return second::leave(&places, older, copy, daemon, inputs, out);
    }
    let kept = match Kept::of(&layout) {
        Ok(Kept::Here(places)) => Kept::Here(places),
        kept => {
            out.err(&by_hand(kept.ok().as_ref()));
            return Ok(Exit::Failed);
        }
    };
    let yes = v.has("yes");
    let is_asked = io::stdin().is_terminal() && io::stdout().is_terminal();
    if !yes && !is_asked {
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
    done(&first, out).map_or_else(|halt| halt.said(out), Result::Ok)
}

/// What to type where Bazhen doesn't keep the version before.
fn by_hand(kept: Option<&Kept>) -> String {
    let how = match kept {
        Some(Kept::By(InstalledBy::Npm, _)) => {
            "npm install -g bazhen@<version>, then bazhen restart"
        }
        Some(Kept::By(InstalledBy::Cargo, _)) => {
            "cargo binstall bazhen@<version>, then bazhen restart"
        }
        Some(Kept::By(..)) => {
            "Homebrew keeps only the newest. An older one can be put in its place by hand"
        }
        _ => "Put the older one in its place, then bazhen restart",
    };
    format!(
        "Bazhen didn't install this one itself, so it has no version before it. {how}. The versions are at \
         {RELEASES}\nIf the older one can't open the database: bazhen docs upgrades"
    )
}

/// What a person agreed to: the copy that takes the database's place, and the terminals closed for it; none
/// where no Bazhen ran that could close them.
pub(super) struct Agreed<'a> {
    pub(super) copy: PathBuf,
    pub(super) closed: Option<Vec<&'a str>>,
}

fn done(first: &First<'_>, out: &mut Out) -> Result<Exit, Halt> {
    let Kept::Here(places) = &first.kept else {
        return Err(Halt::Said(by_hand(None)));
    };
    let runs = restart::running(first.socket, first.daemon, first.inputs)?;
    if runs.is_none()
        && let Some(last) = cut_short(places, first.inputs)
    {
        return first.finished(&last, out);
    }
    let own = first.lasting(DAEMON_BIN);
    let newer = first.installed(&own, None)?;
    let runs = match runs {
        Some((version, started)) if super::is_started_by(&started, &own) && version == newer => {
            let settings = restart::settings_of(&started, "rollback", first.socket, first.inputs)?;
            Some(Running { version, settings })
        }
        Some((version, _)) => {
            return Err(Halt::Said(format!(
                "Bazhen {} runs, and {newer} is the one installed here. {UNCHANGED} bazhen restart starts \
                 that one.",
                printable(&version)
            )));
        }
        None => None,
    };
    let install =
        Install::begin(places).map_err(|why| Halt::Said(format!("{why}\n{UNCHANGED}")))?;
    let Some(older) = before(places) else {
        // The one that runs needs nothing of what a way back to it left.
        let settings = runs.map(|runs| runs.settings.inputs(first.inputs.uid));
        if let Some(Ok(homes)) = settings.map(|inputs| homes::resolve(&inputs)) {
            second::needs_no_carried_copy(Path::new(&homes.data));
        }
        return Err(Halt::Said(format!(
            "There is no version before {newer} here.{}",
            left(places).map_or_else(String::new, |left| format!(
                " To have {left} again: bazhen update"
            ))
        )));
    };
    if !install.is_whole(&older) {
        return Err(Halt::Said(format!(
            "{older}, the version before, isn't whole any more. {UNCHANGED}"
        )));
    }
    drop(install);
    let step = Step {
        first,
        places,
        from: newer,
        to: older,
    };
    Back {
        settings: runs.map(|runs| runs.settings),
        step,
    }
    .done(out)
}

/// What `bazhen-daemon since` says that a copy doesn't hold.
#[derive(Deserialize)]
pub(super) struct Since {
    tasks: Vec<Task>,
    core: Core,
}

#[derive(Deserialize)]
struct Core {
    agents: u64,
    messages: u64,
    devices: u64,
    opened: Vec<Opened>,
}

#[derive(Deserialize, PartialEq, Eq)]
struct Task {
    id: String,
    title: String,
}

impl Task {
    fn called(&self) -> String {
        format!("{} \"{}\"", printable(&self.id), printable(&self.title))
    }
}

/// A terminal that was opened since, or whose agent was started again.
#[derive(Deserialize, PartialEq, Eq)]
pub(super) struct Opened {
    pub(super) id: String,
    /// The agent in it; none in a shell.
    pub(super) agent: Option<String>,
    name: Option<String>,
    pid: Option<String>,
    /// The shells beside the agent in it that were open before: they are closed with it.
    #[serde(skip)]
    beside: Vec<Self>,
}

impl Opened {
    pub(super) fn called(&self) -> String {
        let name = self.name.as_deref().map(printable);
        match (&self.agent, name) {
            (Some(_), Some(name)) => format!("@{name}"),
            (Some(agent), None) => format!("the agent {agent}"),
            (None, Some(name)) => format!("the shell \"{name}\""),
            (None, None) => format!("the shell {}", self.id),
        }
    }

    fn with_pid(&self) -> String {
        let pid = self.pid.as_ref();
        self.called() + &pid.map_or_else(String::new, |pid| format!(" (pid {})", printable(pid)))
    }
}

impl Since {
    /// What the program `own` says of `copy`, for whoever has `settings`.
    pub(super) fn of(own: &Path, copy: &Path, settings: &Settings) -> Result<Self, String> {
        serde_json::from_slice(&told(own, "since", copy, settings)?)
            .map_err(|_| format!("{} didn't say it in words this one knows", own.display()))
    }

    /// Whether a person was told of all that `now` holds, but for messages and agents: those come all the time.
    fn still_says(&self, now: &Self) -> bool {
        self.tasks == now.tasks
            && self.core.devices == now.core.devices
            && self.core.opened == now.core.opened
    }

    pub(super) fn opened(&self) -> &[Opened] {
        &self.core.opened
    }

    /// The tasks that `before` didn't hold yet.
    pub(super) fn made_after(&self, before: &Self) -> Vec<String> {
        let made = self
            .tasks
            .iter()
            .filter(|task| !before.tasks.contains(task));
        made.map(Task::called).collect()
    }

    /// What of it is lost, a line each.
    fn lost(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if !self.tasks.is_empty() {
            let named: Vec<_> = self.tasks.iter().take(NAMED).map(Task::called).collect();
            let more = self.tasks.len() - named.len();
            let more = (more > 0).then(|| format!(" and {more} more"));
            lines.push(format!(
                "{}: {}{}. What is in the notebook stays",
                counted(self.tasks.len() as u64, "task"),
                named.join(", "),
                more.unwrap_or_default()
            ));
        }
        let core = &self.core;
        let counts: Vec<_> = [
            (core.agents, "agent"),
            (core.messages, "message"),
            (core.devices, "paired device"),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, what)| counted(count, what))
        .collect();
        if !counts.is_empty() {
            lines.push(counts.join(", "));
        }
        lines.push("every change since to older tasks, to names and in Settings".to_owned());
        lines
    }
}

fn counted(count: u64, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

/// What the program `own` prints as it does `verb` with `copy`.
pub(super) fn told(
    own: &Path,
    verb: &str,
    copy: &Path,
    settings: &Settings,
) -> Result<Vec<u8>, String> {
    let mut asked = Command::new(own);
    asked.arg(verb).arg(copy).stdin(Stdio::null());
    settings.give(&mut asked);
    let ran = asked.output().map_err(|why| why.to_string())?;
    if ran.status.success() {
        return Ok(ran.stdout);
    }
    Err(String::from_utf8_lossy(&ran.stderr).trim_end().to_owned())
}

/// When the copy at `path` was made, by its name, as a person here says it.
fn made(path: &Path) -> Option<String> {
    let stamp = path.file_stem()?.to_str()?.rsplit('-').next()?;
    let made = jiff::civil::DateTime::strptime("%Y%m%dT%H%M%S", stamp.get(..15)?).ok()?;
    let made = made.to_zoned(jiff::tz::TimeZone::UTC).ok()?;
    let here = made.with_time_zone(jiff::tz::TimeZone::system());
    Some(here.strftime("%Y-%m-%d at %H:%M").to_string())
}

/// The way from the version of `step` that is installed to the one before.
struct Back<'a> {
    step: Step<'a>,
    /// Those of the Bazhen that runs, if one does.
    settings: Option<Settings>,
}

impl Back<'_> {
    fn done(&self, out: &mut Out) -> Result<Exit, Halt> {
        let Step {
            from: newer,
            to: older,
            ..
        } = &self.step;
        let here = Settings::here(self.step.first.inputs);
        let settings = self.settings.as_ref().unwrap_or(&here);
        let fits = self.step.says(settings, &self.unchanged())?;
        match fits.database {
            Read::Known(DatabaseFit::TooNew) => {}
            Read::Known(_) => {
                self.goes_on(&fits, &[])?;
                out.line(&format!(
                    "This goes back from {newer} to {older}. Nothing is lost."
                ));
                if !self.step.first.yes {
                    if !out.is_yes("Restart now? [Y/n] ") {
                        out.line(UNCHANGED);
                        return Ok(Exit::Done);
                    }
                    self.still_fits(&fits, settings, &[])?;
                }
                return self.second(settings, &[], out);
            }
            Read::Unknown(said) => {
                return Err(self.halt(&format!(
                    "{older} says of the database what {newer} doesn't know: {}.",
                    printable(&said)
                )));
            }
        }
        let Some(copy) = fits.copy.as_deref().map(Path::new) else {
            return Err(self.halt(&format!(
                "{newer} changed the database, and there is no copy from before that {older} can open."
            )));
        };
        self.over_a_changed_database(&fits, copy, settings, out)
    }

    fn over_a_changed_database(
        &self,
        fits: &restart::Fits,
        copy: &Path,
        settings: &Settings,
        out: &mut Out,
    ) -> Result<Exit, Halt> {
        let Step { from, to, .. } = &self.step;
        if self.step.first.yes {
            return Err(self.halt(&format!(
                "Going back to {to} loses what Bazhen recorded since the update. --yes doesn't answer that."
            )));
        }
        let own = self.step.places.root.join(from).join(DAEMON_BIN);
        let since = || -> Result<Since, Halt> {
            let mut since = Since::of(&own, copy, settings)
                .map_err(|why| self.halt(&format!("What would be lost can't be told: {why}.")))?;
            self.finds_beside(&mut since.core.opened)?;
            Ok(since)
        };
        let mut lost = since()?;
        self.tries(&own, copy, settings)?;
        loop {
            self.goes_on(fits, &lost.core.opened)?;
            self.is_typed_elsewhere(&lost.core.opened)?;
            self.say(&lost, copy, out);
            let question = match (&self.settings, lost.core.opened.is_empty()) {
                (_, true) => "Go back? [y/N] ",
                (Some(_), false) => "Close these and go back? [y/N] ",
                (None, false) => "Go back all the same? [y/N] ",
            };
            if !out.is_yes_in_words(question) {
                out.line(UNCHANGED);
                return Ok(Exit::Done);
            }
            // The question may have waited for hours.
            let now = since()?;
            if lost.still_says(&now) {
                self.still_fits(fits, settings, &now.core.opened)?;
                break;
            }
            out.line("Meanwhile something changed here.");
            lost = now;
        }
        let ids: Vec<_> = lost.core.opened.iter().map(|it| it.id.as_str()).collect();
        let (copy, ids) = (copy.to_string_lossy(), ids.join(","));
        let mut agreed = vec![&*copy];
        agreed.extend(self.settings.is_some().then_some(&*ids));
        self.second(settings, &agreed, out)
    }

    /// Finds the shells beside each agent that was `opened`.
    fn finds_beside(&self, opened: &mut [Opened]) -> Result<(), Halt> {
        if self.settings.is_none() || opened.iter().all(|it| it.agent.is_none()) {
            return Ok(());
        }
        let state: StateSnapshot = self
            .step
            .first
            .daemon
            .get("/v1/state", CALL)
            .map_err(|_| self.halt("The open shells couldn't be looked at."))?;
        let shells = state.shells.into_iter().filter(|it| !it.state.ended());
        for shell in shells {
            let id = shell.id.as_str();
            let agent = shell.linked_agent_id.as_ref().map(Id::as_str);
            if agent.is_none() || opened.iter().any(|it| it.id == id) {
                continue;
            }
            if let Some(it) = opened.iter_mut().find(|it| it.agent.as_deref() == agent) {
                it.beside.push(Opened {
                    id: id.to_owned(),
                    agent: None,
                    name: shell.name,
                    pid: None,
                    beside: Vec::new(),
                });
            }
        }
        Ok(())
    }

    /// Refuses where the older version says of the database by now what a person wasn't told, or can't go on
    /// with a terminal that isn't among those `closed`.
    fn still_fits(
        &self,
        fits: &restart::Fits,
        settings: &Settings,
        closed: &[Opened],
    ) -> Result<(), Halt> {
        let now = self.step.says(settings, &self.unchanged())?;
        if (&now.database, &now.copy) != (&fits.database, &fits.copy) {
            return Err(self.halt("Meanwhile the database was changed. Run bazhen rollback again."));
        }
        self.goes_on(&now, closed)
    }

    /// Has what was taken away since be written into a second copy of `copy`, before anything is closed. That
    /// one goes again: what is carried once Bazhen is stopped is written anew.
    fn tries(&self, own: &Path, copy: &Path, settings: &Settings) -> Result<(), Halt> {
        #[derive(Deserialize)]
        struct Second {
            second: PathBuf,
        }
        told(own, "try-carry", copy, settings)
            .and_then(|said| serde_json::from_slice(&said).map_err(|why| why.to_string()))
            .map(|Second { second }| {
                let _ = std::fs::remove_file(second);
            })
            .map_err(|why| self.halt(&why))
    }

    /// Refuses where the older version can't go on with a terminal that isn't among those `closed`.
    fn goes_on(&self, fits: &restart::Fits, closed: &[Opened]) -> Result<(), Halt> {
        if self.settings.is_none() {
            return Ok(());
        }
        let to = &self.step.to;
        let left = restart::left_behind(fits, self.step.first.daemon).ok_or_else(|| {
            self.halt(&format!(
                "The open terminals couldn't be looked at, so whether {to} can go on with them isn't known."
            ))
        })?;
        let is_closed = |line: &String| {
            let mut closed = closed.iter().flat_map(|it| it.beside.iter().chain([it]));
            closed.any(|it| line.trim() == it.id)
        };
        let left: Vec<_> = left.into_iter().filter(|line| !is_closed(line)).collect();
        if left.is_empty() {
            return Ok(());
        }
        Err(self.halt(&format!(
            "{to} can't go on with these terminals. Close them first:\n{}\n",
            left.join("\n")
        )))
    }

    /// Refuses in a shell that would be closed.
    fn is_typed_elsewhere(&self, opened: &[Opened]) -> Result<(), Halt> {
        let own = std::env::var("BAZHEN_TERMINAL_ID").unwrap_or_default();
        if self.settings.is_none() {
            return Ok(());
        }
        let is_beside = |it: &&Opened| it.beside.iter().any(|it| it.id == own);
        let why = if opened.iter().any(|it| it.id == own) {
            "was opened since the update, and would be closed".to_owned()
        } else if let Some(agent) = opened.iter().find(is_beside) {
            format!("is beside {}, and would be closed with it", agent.called())
        } else {
            return Ok(());
        };
        Err(self.halt(&format!(
            "This shell {why}. Run bazhen rollback in another terminal."
        )))
    }

    fn say(&self, since: &Since, copy: &Path, out: &mut Out) {
        let Step { from, to, .. } = &self.step;
        let made = made(copy).map_or_else(String::new, |made| format!(" on {made}"));
        out.line(&format!(
            "This goes back from {from} to {to}, with the database as it was{made}.\n\
             What Bazhen recorded since is lost:"
        ));
        for line in since.lost() {
            out.line(&format!("  {line}"));
        }
        let opened = &since.core.opened;
        if self.settings.is_some() && !opened.is_empty() {
            out.line(
                "These were opened or restarted since, and are closed first, with what runs in them:",
            );
            for it in opened {
                out.line(&format!("  {}", it.called()));
                for shell in &it.beside {
                    out.line(&format!("    {} beside it", shell.called()));
                }
            }
        }
        if self.settings.is_none() && !opened.is_empty() {
            self.say_unclosed(opened, out);
        }
        out.line(
            "What you revoked, stopped or switched off since stays so. The newer database is kept beside \
             the older.",
        );
    }

    /// Says what becomes of each that was `opened` where no Bazhen runs that could close it.
    fn say_unclosed(&self, opened: &[Opened], out: &mut Out) {
        let Step { from, to, .. } = &self.step;
        out.line("These were opened or restarted since, and Bazhen isn't running to close them.");
        let (agents, shells): (Vec<_>, Vec<_>) = opened.iter().partition(|it| it.agent.is_some());
        let lists = [
            (
                agents,
                format!("{to} ends these as it starts, with what runs in them:"),
            ),
            (shells, format!("These run on where {to} can't see them:")),
        ];
        for (list, says) in lists.into_iter().filter(|(list, _)| !list.is_empty()) {
            out.line(&says);
            for it in list {
                out.line(&format!("  {}", it.with_pid()));
            }
        }
        out.line(&format!(
            "If {from} still starts, do that first: bazhen start"
        ));
    }

    /// Has the second process do it, with what a person agreed to beyond the version.
    fn second(&self, settings: &Settings, agreed: &[&str], out: &mut Out) -> Result<Exit, Halt> {
        let mut args = vec!["rollback", ON, &self.step.to];
        args.extend(agreed);
        restart::second(&args, settings, self.step.first.socket)
            .and_then(|mut second| second.status())
            .map(|status| restart::ended(status, "rollback", out))
            .map_err(|why| self.halt(&format!("bazhen can't run itself: {why}.")))
    }

    /// What is said after why nothing was changed.
    fn unchanged(&self) -> String {
        let on = self.settings.as_ref();
        on.map_or_else(String::new, |_| format!("; {} runs on", self.step.from))
    }

    fn halt(&self, why: &str) -> Halt {
        let space = if why.ends_with('\n') { "" } else { " " };
        Halt::Said(format!(
            "{why}{space}Nothing was changed{}.",
            self.unchanged()
        ))
    }
}
