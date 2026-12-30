//! The second process of `bazhen update`: the stop, the turn to the new version, its start, and the way
//! back where it doesn't start. It leads a session of its own, so it goes on where the terminal is closed.
//! It sends no signal: a new version that neither answers nor ends is waited for.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use bazhen_client::paths as homes;
use bazhen_install::places::Places;
use bazhen_install::put::{Ended, Install, Update, before, last_update};
use serde::Deserialize;

use crate::Exit;
use crate::absent::{Presence, presence};
use crate::call::{Daemon, Failed};
use crate::daemon_verbs::DAEMON_BIN;
use crate::fmt::printable;
use crate::install::UNCHANGED;
use crate::out::Out;
use crate::restart::Settings;
use crate::restart::{self, Down, POLL, STAYS, UNSTOPPED};
use crate::service::{self, Service};
use crate::update::rollback::{Agreed, Opened, Since, told};
use crate::update::{cut_short, held_by, opens};

/// How long the lock on the install is waited for. The first process has let go of it, but a program that
/// was being started just then may hold its file for a moment longer.
const HELD_WITHIN: Duration = Duration::from_secs(5);
/// How long a service may start a new version again that keeps ending. systemd gives up by itself only on
/// one that ends soon after each start.
const COMES_WITHIN: Duration = Duration::from_mins(2);
/// How the copies of the database begin and end that a start makes before it changes it.
const COPY: (&str, &str) = ("bazhen-before-upgrade-", ".db");

/// Restarts the Bazhen on the daemon's socket, of the install at `places`, into its version `to`.
pub(super) fn run(
    places: &Places,
    to: &str,
    daemon: &Daemon,
    inputs: &homes::Inputs,
    out: &mut Out,
) -> Result<Exit, Failed> {
    let install = match held(places, HELD_WITHIN) {
        Ok(install) => install,
        Err(why) => {
            out.err(&format!("{why}\n{UNSTOPPED}"));
            return Ok(Exit::Failed);
        }
    };
    let from = places.version_in_use().unwrap_or_default();
    if from == to || !install.is_whole(to) {
        out.err(&format!(
            "What is installed was changed meanwhile. {UNSTOPPED} Once more: bazhen update"
        ));
        return Ok(Exit::Failed);
    }
    let homes = match homes::resolve(inputs) {
        Ok(homes) => homes,
        Err(why) => {
            out.err(&format!("{why}\n{UNSTOPPED}"));
            return Ok(Exit::Failed);
        }
    };
    let runs = match daemon.version() {
        Ok(_) => true,
        Err(Failed::NotRunning) => false,
        Err(failed) => return Err(failed),
    };
    let data = PathBuf::from(homes.data);
    let turn = Turn::of(install, places, (from, to), data, daemon, inputs);
    if runs {
        let last = last_update(places);
        // The turn needs the same file, and would fail after the stop.
        if let Err(why) = turn.note(Ended::Begun, None, false) {
            let from = &turn.from;
            out.err(&format!("{why}\nNothing was changed; {from} runs on."));
            return Ok(Exit::Failed);
        }
        // Said by this process, which goes on where the terminal closes as it is read.
        out.line("From here on it finishes by itself.");
        let stays = restart::stays_up(daemon, inputs, out);
        if !matches!(stays, Ok(None)) {
            let _ = turn.install.note(last.as_ref());
        }
        if let Some(exit) = stays? {
            return Ok(exit);
        }
    }
    Ok(turn.done(out))
}

/// Finishes the way back from the version `to` that an update was on as it was cut short: the link leads to
/// the old one already.
pub(super) fn finish(
    places: &Places,
    to: &str,
    daemon: &Daemon,
    inputs: &homes::Inputs,
    out: &mut Out,
) -> Exit {
    let install = match held(places, HELD_WITHIN) {
        Ok(install) => install,
        Err(why) => {
            out.err(&format!("{why}\n{UNCHANGED}"));
            return Exit::Failed;
        }
    };
    let last = cut_short(places, inputs).filter(|last| last.to == to);
    let is_down = presence(Path::new(&daemon.socket())) == Presence::Absent;
    let (Some(last), true, Ok(homes)) = (last, is_down, homes::resolve(inputs)) else {
        out.err(&format!(
            "Something else went on with it meanwhile. {UNCHANGED} bazhen status says what runs."
        ));
        return Exit::Failed;
    };
    let data = PathBuf::from(homes.data);
    let turn = Turn::of(install, places, (last.from, to), data, daemon, inputs);
    let turn = Turn {
        finishes: true,
        asked: last.asked,
        untouched: last.untouched.map(PathBuf::from),
        ..turn
    };
    let how = if last.asked {
        left(to)
    } else {
        failed(to, last.answered)
    };
    let copy = last.copy.map(PathBuf::from);
    let turn = Turn {
        copy: copy.clone().filter(|_| last.asked),
        ..turn
    };
    turn.has_its_database(copy, &how, last.answered, out)
}

/// Leaves the version in use for the one before it, `older`, as a person wishes. Where that can't open the
/// database, it has the copy they `agreed` to, once what was opened since is closed.
pub(super) fn leave(
    places: &Places,
    older: &str,
    agreed: Option<Agreed<'_>>,
    daemon: &Daemon,
    inputs: &homes::Inputs,
    out: &mut Out,
) -> Result<Exit, Failed> {
    let refused = |why: &dyn std::fmt::Display, out: &mut Out| {
        out.err(&format!("{why}\n{UNCHANGED}"));
        Ok(Exit::Failed)
    };
    let install = match held(places, HELD_WITHIN) {
        Ok(install) => install,
        Err(why) => return refused(&why, out),
    };
    let newer = places.version_in_use().unwrap_or_default();
    if before(places).as_deref() != Some(older) || !install.is_whole(older) {
        return refused(&"What is installed was changed meanwhile.", out);
    }
    let homes = match homes::resolve(inputs) {
        Ok(homes) => homes,
        Err(why) => return refused(&why, out),
    };
    let runs = match daemon.version() {
        Ok(_) => true,
        Err(Failed::NotRunning) => false,
        Err(failed) => return Err(failed),
    };
    if let Some(why) = no_longer_holds(places, older, agreed.as_ref(), runs, inputs) {
        return refused(&why, out);
    }
    let own = places.root.join(&newer).join(DAEMON_BIN);
    let settings = Settings::here(inputs);
    let data = PathBuf::from(homes.data);
    let turn = Turn::of(
        install,
        places,
        (older.to_owned(), &newer),
        data,
        daemon,
        inputs,
    );
    let mut turn = Turn {
        before: None,
        asked: true,
        ran: runs,
        ..turn
    };
    let looks = |copy: &Path| Since::of(&own, copy, &settings);
    let seen = match agreed.as_ref().map(|it| looks(&it.copy)).transpose() {
        Ok(seen) => seen,
        Err(why) => return refused(&why, out),
    };
    let last = last_update(places);
    // The turn needs the same file, and would fail after the closing.
    if let Err(why) = turn.note(Ended::Begun, None, true) {
        return refused(&why, out);
    }
    if let (Some(agreed), Some(seen), true) = (&agreed, &seen, runs)
        && let Err(why) = closes(
            places,
            &own,
            agreed,
            seen.opened(),
            &settings,
            &mut turn.closed,
        )
    {
        let _ = turn.install.note(last.as_ref());
        out.err(&format!(
            "{why}\n{}{} changed; {newer} runs on.",
            turn.closed_already(),
            turn.nothing()
        ));
        return Ok(Exit::Failed);
    }
    if runs {
        out.line("From here on it finishes by itself.");
        let stays = restart::stays_up(daemon, inputs, out);
        if !matches!(stays, Ok(None)) {
            let _ = turn.install.note(last.as_ref());
            say(&turn.closed_already(), out);
        }
        if let Some(exit) = stays? {
            return Ok(exit);
        }
    }
    if let (Some(Agreed { copy, .. }), Some(seen)) = (agreed, seen) {
        // Nothing is added any more. Agents worked until the stop, and one may have started another.
        let carried = looks(&copy).and_then(|now| {
            if let Some(other) = now.opened().first().filter(|_| runs) {
                return Err(format!("Meanwhile {} was opened.", other.called()));
            }
            Ok((now.made_after(&seen), untouched(&own, &copy, &settings)?))
        });
        match carried {
            Ok((made, untouched)) => {
                turn.made = made;
                turn.untouched = Some(untouched);
            }
            Err(why) => {
                let _ = turn.install.note(last.as_ref());
                say(&why, out);
                return Ok(turn.runs_on(out));
            }
        }
        turn.copy = Some(copy);
    }
    Ok(turn.back(&left(&newer), true, out))
}

/// Why a person's yes to `older` no longer holds, with what they `agreed` to: whether a Bazhen `runs`, or that
/// the database is one it opens.
fn no_longer_holds(
    places: &Places,
    older: &str,
    agreed: Option<&Agreed<'_>>,
    runs: bool,
    inputs: &homes::Inputs,
) -> Option<String> {
    match agreed {
        Some(agreed) if agreed.closed.is_some() != runs => {
            Some("Bazhen was started or ended meanwhile.".to_owned())
        }
        None if !opens(&places.root.join(older).join(DAEMON_BIN), inputs) => {
            Some(format!("{older} can't open the database as it is now."))
        }
        _ => None,
    }
}

/// Closes what a person `agreed` to, by the program that is in use, once nothing else is `open`. Those it
/// closed are `done`, also where it comes no further.
fn closes(
    places: &Places,
    own: &Path,
    agreed: &Agreed<'_>,
    open: &[Opened],
    settings: &Settings,
    done: &mut Vec<String>,
) -> Result<(), String> {
    let looks = || Since::of(own, &agreed.copy, settings);
    let another = |opened: &[Opened]| {
        let closed = agreed.closed.as_deref().unwrap_or_default();
        let other = opened.iter().find(|it| !closed.contains(&&*it.id))?;
        Some(format!("Meanwhile {} was opened.", other.called()))
    };
    if let Some(why) = another(open) {
        return Err(why);
    }
    for it in open {
        let (noun, id) = match &it.agent {
            Some(agent) => ("agents", agent),
            None => ("shells", &it.id),
        };
        let mut close = Command::new(places.in_use("bazhen"));
        close.args([noun, "close", id, "--confirm-busy"]);
        let ran = close.stdin(Stdio::null()).output();
        let ran = ran.map_err(|why| why.to_string())?;
        // An agent takes its shells with it, one of these perhaps.
        if !ran.status.success() && looks()?.opened().contains(it) {
            let why = String::from_utf8_lossy(&ran.stderr).trim_end().to_owned();
            return Err(format!("{} couldn't be closed: {why}", it.called()));
        }
        done.push(it.called());
    }
    match looks()?.opened() {
        [] => Ok(()),
        [left, ..] => Err(another(std::slice::from_ref(left))
            .unwrap_or_else(|| format!("{} is still open.", left.called()))),
    }
}

/// Has the program `own` carry what was taken away since into `copy`, and gives where the untouched one is.
fn untouched(own: &Path, copy: &Path, settings: &Settings) -> Result<PathBuf, String> {
    #[derive(Deserialize)]
    struct Carried {
        untouched: PathBuf,
    }
    serde_json::from_slice::<Carried>(&told(own, "carry", copy, settings)?)
        .map(|carried| carried.untouched)
        .map_err(|why| why.to_string())
}

/// How it is said that a person left the version `to`.
fn left(to: &str) -> String {
    format!("{to} was left")
}

/// How the version `to` failed.
pub(super) fn failed(to: &str, answered: bool) -> String {
    if answered {
        format!("{to} ended right after its start")
    } else {
        format!("{to} didn't start")
    }
}

/// The install, once nobody else changes it, for at most `limit`.
fn held(places: &Places, limit: Duration) -> Result<Install<'_>, bazhen_install::Failed> {
    let begun = Instant::now();
    loop {
        match Install::begin(places) {
            Err(bazhen_install::Failed::Busy) if begun.elapsed() < limit => sleep(POLL),
            install => return install,
        }
    }
}

/// The copies of the database in the folder `data`, the oldest first.
fn copies(data: &Path) -> Vec<PathBuf> {
    let is_copy = |path: &PathBuf| {
        let name = path.file_name().and_then(|name| name.to_str());
        name.is_some_and(|name| name.starts_with(COPY.0) && name.ends_with(COPY.1))
    };
    let entries = std::fs::read_dir(data).into_iter().flatten().flatten();
    let mut copies: Vec<_> = entries.map(|entry| entry.path()).filter(is_copy).collect();
    copies.sort();
    copies
}

/// How `bazhen-daemon put-back` exits where a Bazhen kept its locks.
const HELD: i32 = 75;

/// What `bazhen-daemon put-back` prints.
#[derive(Deserialize)]
struct PutBack {
    /// Where the new version's database is from then on, if the old one couldn't open it.
    aside: Option<String>,
}

/// Why the old version didn't look after its database.
enum NotPut {
    /// Somebody's Bazhen has the locks, of either version.
    Held(String),
    Failed(String),
}

/// A Bazhen that runs: which it says it is, and what its start said.
struct Up {
    version: String,
    said: String,
}

/// The turn from one version to another, while no Bazhen runs.
struct Turn<'a> {
    install: Install<'a>,
    places: &'a Places,
    from: String,
    to: &'a str,
    /// The version before `from`, which it is again where this comes to nothing.
    before: Option<String>,
    data: PathBuf,
    /// The copies of the database that were there before the stop.
    copies: Vec<PathBuf>,
    daemon: &'a Daemon,
    socket: String,
    service: Option<Service>,
    /// Whether it only finishes a way back that was cut short, which then is no failure.
    finishes: bool,
    /// Whether a person wishes to have `from` again, which is no failure either.
    asked: bool,
    /// Whether `to` ran before.
    ran: bool,
    /// What was closed for it.
    closed: Vec<String>,
    /// The tasks made between the last look and the stop.
    made: Vec<String>,
    /// The copy that they agreed to, and where the untouched one is.
    copy: Option<PathBuf>,
    untouched: Option<PathBuf>,
}

impl<'a> Turn<'a> {
    fn of(
        install: Install<'a>,
        places: &'a Places,
        (from, to): (String, &'a str),
        data: PathBuf,
        daemon: &'a Daemon,
        inputs: &homes::Inputs,
    ) -> Self {
        let socket = daemon.socket();
        Self {
            before: before(places),
            copies: copies(&data),
            install,
            places,
            from,
            to,
            data,
            daemon,
            service: Service::of(&socket, inputs, std::env::vars_os().collect()),
            socket,
            finishes: false,
            asked: false,
            ran: true,
            closed: Vec::new(),
            copy: None,
            untouched: None,
            made: Vec::new(),
        }
    }

    /// From here on every way leads to a start, or says what is left to do.
    fn done(self, out: &mut Out) -> Exit {
        let to = self.to;
        if let Err(why) = self.install.turn(to) {
            say(&why.to_string(), out);
            return self.back(&format!("{to} wasn't started"), false, out);
        }
        match self.comes_up() {
            Ok(up) => self.up(&up, out),
            Err(down) => {
                say(&down.said, out);
                self.back(&failed(to, down.answered), down.answered, out)
            }
        }
    }

    /// Starts the version that the link leads to, and gives the one that runs once it stays.
    fn comes_up(&self) -> Result<Up, Down> {
        let down = match restart::starts(&self.places.in_use("bazhen"), &self.socket) {
            Ok(said) => match self.daemon.version() {
                Ok(version) => return Ok(Up { version, said }),
                Err(_) => Down::after_it_answered(),
            },
            Err(down) => down,
        };
        self.settles(down)
    }

    /// Waits for the Bazhen that is `down` so far as long as it holds the daemon's lock, as while it
    /// changes a big database, or its service starts it again: each such start opens the database. Gives
    /// the one that runs once it stays.
    fn settles(&self, mut down: Down) -> Result<Up, Down> {
        let is_held = || presence(Path::new(&self.socket)) != Presence::Absent;
        let comes_back = || self.service.as_ref().is_some_and(Service::comes_back);
        let stays = || {
            if !self.daemon.answers().unwrap_or(false) {
                return None;
            }
            down.answered = true;
            let version = restart::stayed(&self.socket, STAYS).then(|| self.daemon.version());
            let said = String::new();
            Some(Up {
                version: version?.ok()?,
                said,
            })
        };
        settled(is_held, comes_back, stays, COMES_WITHIN).ok_or(down)
    }

    /// Goes back to the old version: the link first, so that whoever starts Bazhen from then on starts that
    /// one, which leaves a database alone that it can't open. Then it puts back the one it can.
    fn back(self, how: &str, answered: bool, out: &mut Out) -> Exit {
        let copy = self.new_copy();
        let _ = self.note(Ended::GoesBack, copy.as_deref(), answered);
        if let Err(why) = self.install.turn_back(&self.from, self.before.as_deref()) {
            say(&why.to_string(), out);
            return self.comes_to_nothing(how, answered, out);
        }
        self.has_its_database(copy, how, answered, out)
    }

    /// The way back once the link leads to the old version: that looks after its database, with the `copy`
    /// where it needs one, and is started.
    fn has_its_database(
        self,
        copy: Option<PathBuf>,
        how: &str,
        answered: bool,
        out: &mut Out,
    ) -> Exit {
        let put = match self.put_back(copy.as_deref()) {
            // A new one that began before the link was turned, or an old one that somebody started since.
            Err(NotPut::Held(_)) => {
                if let Ok(up) = self.settles(Down::unsaid()) {
                    let lost = format!("{} lost.", self.nothing());
                    return self.follows(&up, how, &lost, answered, out);
                }
                // It may have changed the database only now.
                let copy = copy.or_else(|| self.new_copy());
                let _ = self.note(Ended::GoesBack, copy.as_deref(), answered);
                self.put_back(copy.as_deref())
            }
            put => put,
        };
        match put {
            Ok(aside) => {
                let lost = self.lost(aside.as_deref(), answered);
                self.old_again(how, &lost, answered, out)
            }
            Err(NotPut::Held(why)) => {
                let service = || self.service.as_ref().and_then(Service::process);
                let held = held_by(Path::new(&self.socket), service).unwrap_or(why);
                out.err(&format!(
                    "{how}, and whether {} can run again isn't known: {} {}bazhen status says what runs.",
                    self.from,
                    held.trim_end(),
                    self.closed_already()
                ));
                Exit::Failed
            }
            Err(NotPut::Failed(why)) => {
                say(&why, out);
                // Its database is still there, and no other version can open it.
                self.leads_to_the_new(out);
                self.comes_to_nothing(how, answered, out)
            }
        }
    }

    /// Ends where the old version can't have its database, or the link. A new one that a person only wished
    /// to leave is sound, and starts again if the link leads to it.
    fn comes_to_nothing(self, how: &str, answered: bool, out: &mut Out) -> Exit {
        if self.asked && self.places.version_in_use().as_deref() == Some(self.to) {
            let _ = self.note(Ended::Updated, None, false);
            return self.runs_on(out);
        }
        self.stays_down(how, answered, out)
    }

    /// Names what was closed for a way back that came to nothing.
    fn closed_already(&self) -> String {
        if self.closed.is_empty() {
            return String::new();
        }
        format!("Closed already: {}. ", self.closed.join(", "))
    }

    /// How it is said that nothing was lost or changed, beyond what was closed.
    fn nothing(&self) -> &'static str {
        if self.closed.is_empty() {
            "Nothing was"
        } else {
            "Nothing else was"
        }
    }

    /// Has the link lead to the new version again: the link first, as a full disk has room for that alone.
    fn leads_to_the_new(&self, out: &mut Out) {
        if let Err(why) = self.install.turn_back(self.to, Some(&self.from)) {
            say(&why.to_string(), out);
        }
    }

    fn stays_down(&self, how: &str, answered: bool, out: &mut Out) -> Exit {
        let _ = self.note(Ended::Down, None, answered);
        out.err(&format!(
            "{how}, and the way back to {} failed. {}{} lost. Bazhen isn't running; agents and shells run \
             on. Once that is put right: bazhen start\nTo go back then: bazhen rollback",
            self.from,
            self.closed_already(),
            self.nothing()
        ));
        Exit::Failed
    }

    /// What became of what was recorded, the new version's database being `aside` where it was changed.
    fn lost(&self, aside: Option<&str>, answered: bool) -> String {
        match aside.map(printable) {
            None => format!("{} lost.", self.nothing()),
            Some(aside) if self.asked => format!("The newer database is {aside}"),
            Some(aside) if answered => format!(
                "It has the database from before; what was recorded in those seconds is in {aside}"
            ),
            Some(aside) => format!(
                "It has the database from before, and nothing was lost. The one that {} changed is {aside}",
                self.to
            ),
        }
    }

    /// The copy of the database that the new version made: the first, as a later one is of what it had
    /// changed already. Or the one that a person agreed to.
    fn new_copy(&self) -> Option<PathBuf> {
        if self.copy.is_some() {
            return self.copy.clone();
        }
        let made = copies(&self.data).into_iter();
        made.filter(|copy| !self.copies.contains(copy)).min()
    }

    /// Has the old version's program look whether it can open the database, and put the `copy` in its place
    /// where it can't. Gives where the new one's is from then on.
    fn put_back(&self, copy: Option<&Path>) -> Result<Option<String>, NotPut> {
        let old = self.places.root.join(&self.from).join(DAEMON_BIN);
        let mut put = Command::new(&old);
        put.arg("put-back").args(copy).stdin(Stdio::null());
        let ran = put
            .output()
            .map_err(|why| NotPut::Failed(why.to_string()))?;
        if !ran.status.success() {
            let why = String::from_utf8_lossy(&ran.stderr).into_owned();
            return Err(if ran.status.code() == Some(HELD) {
                NotPut::Held(why)
            } else {
                NotPut::Failed(why)
            });
        }
        serde_json::from_slice::<PutBack>(&ran.stdout)
            .map(|put| put.aside)
            .map_err(|_| NotPut::Failed(format!("{} didn't say what it did.", old.display())))
    }

    /// Starts the old version, in use again; `how` the new one failed, and what is `lost`.
    fn old_again(self, how: &str, lost: &str, answered: bool, out: &mut Out) -> Exit {
        match self.comes_up() {
            Ok(up) => self.follows(&up, how, lost, answered, out),
            Err(down) => {
                let _ = self.note(Ended::Down, None, answered);
                say(&down.said, out);
                let either = if self.asked { "" } else { " either" };
                out.err(&format!(
                    "{how}, and {} didn't start{either}. {lost}\n{}Bazhen isn't running. Agents and \
                     shells run on. bazhen start tries again.",
                    self.from,
                    self.closed_already()
                ));
                if self.asked {
                    out.err(&self.has_it_again());
                }
                self.names_the_untouched_copy(out);
                Exit::Failed
            }
        }
    }

    /// Names the tasks that a person wasn't told of as they agreed.
    fn names_what_was_made(&self, out: &mut Out) {
        if !self.made.is_empty() {
            out.line(&format!(
                "Made meanwhile, so lost too, and still in the newer database: {}",
                self.made.join(", ")
            ));
        }
    }

    /// How a person has the version again that they left, and what it recorded.
    fn has_it_again(&self) -> String {
        let to = self.to;
        if self.copy.is_none() {
            return format!("To have {to} again: bazhen update");
        }
        format!(
            "To have {to} again, without what was recorded since: bazhen update\nWith that: bazhen docs \
             upgrades"
        )
    }

    fn names_the_untouched_copy(&self, out: &mut Out) {
        if let Some(untouched) = &self.untouched {
            out.err(&format!(
                "The copy as it was is {}. A device you revoked since still gets in with that.",
                printable(&untouched.to_string_lossy())
            ));
        }
    }

    /// Starts the version in use again, if it ran, as it can't be left. It has its own database.
    fn runs_on(self, out: &mut Out) -> Exit {
        if !self.ran {
            out.err(UNCHANGED);
            return Exit::Failed;
        }
        let up = self.comes_up();
        let lost = format!("{}{} lost", self.closed_already(), self.nothing());
        match up {
            Ok(up) => {
                needs_no_carried_copy(&self.data);
                out.err(&format!("{lost}; {} runs again.", printable(&up.version)));
            }
            Err(down) => {
                say(&down.said, out);
                out.err(&format!(
                    "{lost}, but {} didn't start again. Agents and shells run on. bazhen start tries again.",
                    self.to
                ));
            }
        }
        Exit::Failed
    }

    /// Says which one is `up` on the way back, and has the link lead to the new version if it is that.
    fn follows(self, up: &Up, how: &str, lost: &str, answered: bool, out: &mut Out) -> Exit {
        let (from, to) = (&self.from, self.to);
        if up.version == *from {
            needs_no_carried_copy(&self.data);
            let _ = self.note(Ended::WentBack, None, answered);
            if self.asked {
                out.line(&format!("Bazhen {from} runs{}. {lost}", self.at()));
                self.names_what_was_made(out);
                out.line(&self.has_it_again());
                return Exit::Done;
            }
            if self.finishes {
                out.line(&format!("Bazhen {from} runs again{}. {lost}", self.at()));
                return Exit::Done;
            }
            out.err(&format!("{how}, so {from} runs again. {lost}"));
            return Exit::Failed;
        }
        if up.version == to {
            self.leads_to_the_new(out);
            if self.asked {
                needs_no_carried_copy(&self.data);
                let _ = self.note(Ended::Updated, None, false);
                out.err(&format!(
                    "Something else started {to} meanwhile.\n{}{} lost; {to} runs.",
                    self.closed_already(),
                    self.nothing()
                ));
                return Exit::Failed;
            }
            return self.up(up, out);
        }
        out.err(&format!(
            "{how}. {from} is installed again, but Bazhen {} runs: something else started it. {}{lost} To \
             restart into {from}: bazhen restart",
            printable(&up.version),
            self.closed_already()
        ));
        Exit::Failed
    }

    /// Says that the new version is `up`, and what its start said after its first line, which says no
    /// more; or which other runs in its place.
    fn up(self, up: &Up, out: &mut Out) -> Exit {
        let to = self.to;
        if up.version != to {
            out.err(&format!(
                "Bazhen {} runs, not {to}, which is installed: something else started it. To restart into \
                 {to}: bazhen restart",
                printable(&up.version)
            ));
            return Exit::Failed;
        }
        let _ = self.note(Ended::Updated, None, false);
        let mut back = String::new();
        // Else the folder of the one that runs would go.
        if self.places.version_in_use().as_deref() == Some(to) {
            self.install.clear();
            needs_no_carried_copy(&self.data);
            if let Some(before) = before(self.places) {
                back = format!(". To go back to {before}: bazhen rollback");
            }
        }
        out.line(&format!("Bazhen {to} runs{}{back}", self.at()));
        for line in up.said.lines().skip(1) {
            out.line(line);
        }
        Exit::Done
    }

    /// Where the page of the one that runs is.
    fn at(&self) -> String {
        service::page(self.daemon).map_or_else(String::new, |page| format!(", at {page}"))
    }

    /// Keeps how far it came for `bazhen status`, and for whoever finishes it, and whether the new version
    /// `answered`. Once Bazhen is stopped, it goes on without room for that.
    fn note(
        &self,
        ended: Ended,
        copy: Option<&Path>,
        answered: bool,
    ) -> Result<(), bazhen_install::Failed> {
        self.install.note(Some(&Update {
            from: self.from.clone(),
            to: self.to.to_owned(),
            ended,
            copy: copy.map(|copy| copy.to_string_lossy().into_owned()),
            answered,
            asked: self.asked,
            untouched: self
                .untouched
                .as_ref()
                .filter(|untouched| untouched.exists())
                .map(|untouched| untouched.to_string_lossy().into_owned()),
        }))
    }
}

/// Removes from the folder `data` what ways back left of carrying, each as big as the database: the untouched
/// copy, and what those that were cut short tried. A Bazhen runs that needs none of it, and the try of another
/// that is under way is overtaken by that.
pub(super) fn needs_no_carried_copy(data: &Path) {
    let kinds = ["bazhen-untouched-", "bazhen-tried-", "bazhen-carrying."];
    for entry in std::fs::read_dir(data).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if kinds.iter().any(|kind| name.starts_with(kind)) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Gives the Bazhen that `stays`. One that holds the lock is waited for however long, and one that `comes_back`
/// for `limit` from when nobody was first seen to hold it. It gives up only while nobody does.
fn settled(
    is_held: impl Fn() -> bool,
    comes_back: impl Fn() -> bool,
    mut stays: impl FnMut() -> Option<Up>,
    limit: Duration,
) -> Option<Up> {
    let mut down = None;
    loop {
        if !is_held() {
            let since = *down.get_or_insert_with(Instant::now);
            // The service last: once it is at rest, nothing starts another.
            if since.elapsed() >= limit || !comes_back() {
                return None;
            }
        }
        if let Some(up) = stays() {
            return Some(up);
        }
        sleep(POLL);
    }
}

fn say(why: &str, out: &mut Out) {
    let why = why.trim_end();
    if !why.is_empty() {
        out.err(why);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::testing::Dir;

    #[test]
    fn gives_up_on_a_service_that_keeps_trying_but_never_on_one_that_holds_the_lock() {
        const LIMIT: Duration = Duration::from_millis(400);
        let begun = Instant::now();
        assert!(settled(|| false, || true, || None, LIMIT).is_none());
        assert!((LIMIT..LIMIT * 10).contains(&begun.elapsed()));

        // Down at first, and from then on it holds the lock, four times as long as the limit.
        let looks = Cell::new(0);
        let is_held = || looks.replace(looks.get() + 1) > 0;
        let begun = Instant::now();
        let up = || {
            (begun.elapsed() > LIMIT * 4).then(|| Up {
                version: "0.2.0".to_owned(),
                said: String::new(),
            })
        };
        assert!(settled(is_held, || true, up, LIMIT).is_some());
        assert!(settled(|| false, || false, || None, LIMIT * 100).is_none());
    }

    #[test]
    fn waits_for_the_install_while_another_holds_it_and_not_for_ever() {
        let dir = Dir::new("update-held");
        let places = Places::of_home(&dir.0);
        let first = Install::begin(&places).unwrap();
        let busy = held(&places, Duration::from_millis(50));
        assert!(
            matches!(busy, Err(bazhen_install::Failed::Busy)),
            "{busy:?}"
        );
        std::thread::scope(|scope| {
            scope.spawn(|| {
                sleep(Duration::from_millis(300));
                drop(first);
            });
            held(&places, Duration::from_secs(9)).unwrap();
        });
    }
}
