//! `bazhen restart`: the Bazhen that runs is stopped and started again with the home and the settings it
//! had, whatever this terminal has. All that can be known beforehand is asked before anything stops.
//! From the stop on, a second process in a session of its own does the work: this one may be a command
//! in a terminal that goes with the connection it came over.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use bazhen_client::layout::program;
use bazhen_client::paths::{self as homes, LOCK_WAIT};
use bazhen_install::lasting::lasting;
use bazhen_protocol::agents::CallerResponse;
use bazhen_protocol::daemon::{DaemonStarted, DatabaseFit, STARTED_WITH};
use serde::Deserialize;

use crate::Exit;
use crate::absent::{Presence, presence, unanswering_text, unbound_text};
use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::daemon_verbs::{Told, tell_to_stop, whole_daemon_path};
use crate::fmt::printable;
use crate::out::Out;
use crate::paths::{Socket, same_socket};
use crate::service::{self, Service};

/// The word by which the first process starts the second, and the one where it found none running.
const ON: &str = "run";
const ON_NONE: &str = "run-none";
pub(crate) const POLL: Duration = Duration::from_millis(100);
/// How long the new one has to be the same process before it counts as started.
pub(crate) const STAYS: Duration = Duration::from_secs(5);
/// How long one that was told to stop has to end. It drains for at most [`homes::DRAIN`]; a busy
/// computer may take far longer.
const ENDS_WITHIN: Duration = Duration::from_secs(60);

pub(crate) const UNSTOPPED: &str = "Nothing was stopped.";
const BY_HAND: &str = "bazhen stop, then bazhen start";
/// It will end, and nothing starts the next.
const TOO_LONG: &str = "Bazhen was told to stop a minute ago and hasn't ended, so no new one was started. \
     Agents and shells run on. Once bazhen status says that it isn't running: bazhen start";

/// Whether `word`, after `restart`, is the first process's to the second.
pub(crate) fn is_second(word: &str) -> bool {
    [ON, ON_NONE].contains(&word)
}

/// Why nothing was stopped.
pub(crate) enum Halt {
    Said(String),
    /// The same, with an exit code of its own.
    As(Exit, String),
    Failed(Failed),
}

impl From<Failed> for Halt {
    fn from(failed: Failed) -> Self {
        Self::Failed(failed)
    }
}

impl Halt {
    /// Says it, and that it is why the command failed.
    pub(crate) fn said(self, out: &mut Out) -> Result<Exit, Failed> {
        match self {
            Self::Said(why) => {
                out.err(&why);
                Ok(Exit::Failed)
            }
            Self::As(exit, why) => {
                out.err(&why);
                Ok(exit)
            }
            Self::Failed(failed) => Err(failed),
        }
    }
}

/// What the Bazhen to be started has otherwise than this terminal: variables set, or taken away.
pub(crate) struct Settings(Vec<(&'static str, Option<String>)>);

impl Settings {
    /// Those of [`STARTED_WITH`] as the running Bazhen has them. One it doesn't know stays as it is here.
    pub(crate) fn of(started: &DaemonStarted) -> Self {
        let told = STARTED_WITH
            .into_iter()
            .filter(|name| started.names.iter().any(|told| told == name));
        let its = |name: &str| {
            let had = started.settings.entries().iter().find(|(n, _)| n == name);
            had.map(|(_, value)| value.clone())
        };
        Self(told.map(|name| (name, its(name))).collect())
    }

    /// Where none runs: this terminal's, with the home that `--home` names.
    pub(crate) fn here(inputs: &homes::Inputs) -> Self {
        let home = inputs.home_flag.clone();
        Self(
            home.map(|home| ("BAZHEN_HOME", Some(home)))
                .into_iter()
                .collect(),
        )
    }

    pub(crate) fn give(&self, command: &mut Command) {
        for (name, value) in &self.0 {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
    }

    /// The environment a command given these has.
    fn env(&self) -> Vec<(OsString, OsString)> {
        let is_kept = |name: &OsString| !self.0.iter().any(|(n, _)| name == n);
        let kept = std::env::vars_os().filter(|(name, _)| is_kept(name));
        let its = self.0.iter();
        let its = its.filter_map(|(name, value)| Some(((*name).into(), value.as_ref()?.into())));
        kept.chain(its).collect()
    }

    /// Where the Bazhen started with these has its places.
    pub(crate) fn inputs(&self, uid: u32) -> homes::Inputs {
        homes::Inputs::of(None, uid, |name| {
            let its = self.0.iter().find(|(n, _)| *n == name);
            its.map_or_else(|| std::env::var(name).ok(), |(_, value)| value.clone())
        })
    }
}

pub(crate) fn run(
    p: &Parsed,
    socket: &Socket,
    daemon: &Daemon,
    inputs: &homes::Inputs,
    out: &mut Out,
) -> Result<Exit, Failed> {
    if p.has("port") {
        out.err("restart takes no --port: Bazhen starts again on the one it had");
        return Ok(Exit::Usage);
    }
    if let Some(word) = p.word(1) {
        return again(daemon, inputs, word == ON_NONE, out);
    }
    restarted(socket, daemon, inputs, out)
}

/// The first process: looks at all that can be known beforehand, and has the second do the work.
pub(crate) fn restarted(
    socket: &Socket,
    daemon: &Daemon,
    inputs: &homes::Inputs,
    out: &mut Out,
) -> Result<Exit, Failed> {
    let (settings, ran) = match checked(socket, daemon, inputs, out) {
        Ok(Some(checked)) => checked,
        Ok(None) => return Ok(Exit::Failed),
        Err(halt) => return halt.said(out),
    };
    let on = if ran { ON } else { ON_NONE };
    let second = second(&["restart", on], &settings, socket);
    match second.and_then(|mut second| second.status()) {
        Ok(status) => Ok(ended(status, "restart", out)),
        Err(why) => {
            out.err(&format!("bazhen can't run itself: {why}. {UNSTOPPED}"));
            Ok(Exit::Failed)
        }
    }
}

/// This program with `args`, in a session of its own, for the Bazhen on `socket` and with its `settings`.
pub(crate) fn second(
    args: &[&str],
    settings: &Settings,
    socket: &Socket,
) -> std::io::Result<Command> {
    let mut second = Command::new(program()?);
    second.args(args).stdin(Stdio::null());
    settings.give(&mut second);
    second.env("BAZHEN_SOCKET", &socket.path);
    bazhen_pid::leads_a_session(&mut second);
    Ok(second)
}

/// Ends as the second process did, which has said how it went unless it was ended from outside.
pub(crate) fn ended(status: ExitStatus, verb: &str, out: &mut Out) -> Exit {
    if let Some(code) = status.code() {
        return u8::try_from(code).map_or(Exit::Failed, Exit::Code);
    }
    out.err(&format!(
        "bazhen {verb} was ended before it was through. To see whether Bazhen runs: bazhen status"
    ));
    Exit::Failed
}

/// The settings to start again with, and whether one runs, once nothing is known that would keep the
/// installed Bazhen from taking over; none where it was said why it isn't there.
fn checked(
    socket: &Socket,
    daemon: &Daemon,
    inputs: &homes::Inputs,
    out: &mut Out,
) -> Result<Option<(Settings, bool)>, Halt> {
    let running = running(socket, daemon, inputs)?;
    let Some(own) = whole_daemon_path("bazhen restart", out) else {
        return Ok(None);
    };
    let (before, started) = running.unzip();
    let settings = if let Some(started) = &started {
        is_of_its_install(started, &own)?;
        settings_of(started, "restart", socket, inputs)?
    } else {
        Settings::here(inputs)
    };
    let halt = |why: String| Halt::Said(format!("{}\n{UNSTOPPED}", why.trim_end()));
    service::settings_hold(&own, |check| settings.give(check)).map_err(halt)?;
    let fits = fits(&own, &settings).map_err(halt)?;
    match &fits.database {
        Read::Known(DatabaseFit::New | DatabaseFit::Opens | DatabaseFit::Changes) => {}
        Read::Known(DatabaseFit::TooNew) => {
            let newer = before.as_deref().unwrap_or("a newer one");
            return Err(Halt::Said(format!(
                "Bazhen {} is installed, and can't open the database that {} changed. {UNSTOPPED}",
                printable(&fits.version),
                printable(newer)
            )));
        }
        Read::Unknown(said) => {
            return Err(halt(format!(
                "Bazhen {} is installed, and says of the database what this bazhen doesn't know: {}",
                printable(&fits.version),
                printable(said)
            )));
        }
    }
    if before.is_some() {
        goes_on_with_its_terminals(&fits, daemon, out)?;
    }
    Ok(Some((settings, before.is_some())))
}

/// The Bazhen that runs, by its version and what it was started with; none where none runs.
pub(crate) fn running(
    socket: &Socket,
    daemon: &Daemon,
    inputs: &homes::Inputs,
) -> Result<Option<(String, DaemonStarted)>, Halt> {
    if runs(Path::new(&socket.path), daemon)? {
        return Ok(Some((daemon.version()?, started(daemon)?)));
    }
    elsewhere(socket, inputs)?;
    Ok(None)
}

/// The settings of the Bazhen that was `started`, for `bazhen <verb>` to start the next one with, once it
/// is the one this terminal means and would have its data where it has it now.
pub(crate) fn settings_of(
    started: &DaemonStarted,
    verb: &str,
    socket: &Socket,
    inputs: &homes::Inputs,
) -> Result<Settings, Halt> {
    let settings = Settings::of(started);
    let its = settings.inputs(inputs.uid);
    is_the_one_meant(verb, socket, inputs, &its)?;
    stays_on_its_data(verb, socket, inputs, &its, &settings)?;
    Ok(settings)
}

/// Whether a Bazhen answers. One that is stopping or still starting is waited for.
fn runs(socket: &Path, daemon: &Daemon) -> Result<bool, Halt> {
    let begun = Instant::now();
    let mut doubted = false;
    loop {
        if daemon.answers()? {
            return Ok(true);
        }
        let why = match presence(socket) {
            Presence::Absent => return Ok(false),
            Presence::Unbound { .. } if begun.elapsed() < LOCK_WAIT => None,
            Presence::Unbound { lock } => Some(unbound_text(&lock)),
            // It may have bound its socket since it was asked.
            Presence::Unanswering(_) if !doubted => {
                doubted = true;
                None
            }
            Presence::Unanswering(why) => Some(unanswering_text(socket, &why)),
        };
        if let Some(why) = why {
            return Err(Halt::Said(format!("{why}. {UNSTOPPED}")));
        }
        sleep(POLL);
    }
}

/// Refuses in a shell of a Bazhen that is down and had another home than this environment names: what
/// would start is not the one meant.
fn elsewhere(socket: &Socket, inputs: &homes::Inputs) -> Result<(), Halt> {
    let its_own =
        homes::resolve(inputs).is_ok_and(|homes| same_socket(&homes.socket, &socket.path));
    if !socket.from_env || its_own {
        return Ok(());
    }
    Err(Halt::Said(
        "The Bazhen of this shell isn't running, and which home it had isn't known here. Start it \
         with: bazhen start --home <its folder>"
            .to_owned(),
    ))
}

fn started(daemon: &Daemon) -> Result<DaemonStarted, Halt> {
    let failed = match daemon.get("/v1/daemon/started", CALL) {
        Ok(started) => return Ok(started),
        Err(failed) => failed,
    };
    let is_older = match &failed {
        Failed::NoRoute(_) => true,
        // An agent is refused every path its daemon doesn't know; one that isn't who it says, every path.
        Failed::Rejected(rejection) if rejection.status == 403 => daemon
            .get::<CallerResponse>("/v1/caller", CALL)
            .is_ok_and(|caller| caller.agent_id.is_some()),
        _ => false,
    };
    if !is_older {
        return Err(failed.into());
    }
    Err(Halt::Said(format!(
        "This Bazhen is older than bazhen restart. This once: {BY_HAND}."
    )))
}

/// Refuses where this terminal itself names a home whose data isn't that of the Bazhen that runs, which
/// has `its` places: by `--home`, by `BAZHEN_HOME`, or by a `HOME` of its own. A shell of a Bazhen with a
/// home of its own names none: it only has the socket.
fn is_the_one_meant(
    verb: &str,
    socket: &Socket,
    inputs: &homes::Inputs,
    its: &homes::Inputs,
) -> Result<(), Halt> {
    let (Ok(here), Ok(there)) = (homes::resolve(inputs), homes::resolve(its)) else {
        return Ok(());
    };
    let word = |value: &str| printable(&service::shell_word(value));
    // By what it is named, what restarts the one that runs, and what the other.
    let (name, this, other) = match (&inputs.home_flag, &inputs.bazhen_home) {
        (Some(home), _) => (
            "--home",
            format!("bazhen {verb}"),
            format!("bazhen {verb} --home {}", word(home)),
        ),
        (None, Some(home)) => (
            "BAZHEN_HOME",
            format!("env -u BAZHEN_HOME bazhen {verb}"),
            format!("BAZHEN_HOME={} bazhen {verb}", word(home)),
        ),
        (None, None) if is_same_folder(&inputs.home, &its.home) => return Ok(()),
        (None, None) => (
            "HOME",
            format!("HOME={} bazhen {verb}", word(&its.home)),
            format!("HOME={} bazhen {verb}", word(&inputs.home)),
        ),
    };
    if is_same_folder(&here.data, &there.data) {
        return Ok(());
    }
    // Two on one socket can't both run.
    let other = if same_socket(&here.socket, &socket.path) {
        format!("To change to the other: {BY_HAND}")
    } else {
        format!("To {verb} the other: BAZHEN_SOCKET= {other}")
    };
    Err(Halt::Said(format!(
        "The Bazhen that runs has its data in {}, and {name} here leads to {}. {UNSTOPPED}\n\
         To {verb} the one that runs: {this}\n{other}",
        printable(&there.data),
        printable(&here.data)
    )))
}

/// Refuses where the Bazhen that runs, which has `its` places, would start again through a service that
/// has its data elsewhere: one whose unit sets a variable that this one was started without.
fn stays_on_its_data(
    verb: &str,
    socket: &Socket,
    inputs: &homes::Inputs,
    its: &homes::Inputs,
    settings: &Settings,
) -> Result<(), Halt> {
    let Some(service) = Service::starting(&socket.path, its, settings.env()) else {
        return Ok(());
    };
    let Ok(there) = homes::resolve(its) else {
        return Ok(());
    };
    if is_same_folder(service.data(), &there.data) {
        return Ok(());
    }
    let mut said = format!(
        "The Bazhen that runs has its data in {}, and its service would start it on {}. {UNSTOPPED}\n\
         To {verb} the one that runs: {}, then bazhen {verb}",
        printable(&there.data),
        printable(service.data()),
        service.removal(socket)
    );
    // With other settings here a start would pass the service over.
    if Service::starting(&socket.path, inputs, std::env::vars_os().collect()).is_some() {
        said.push_str("\nTo change to the service's: ");
        said.push_str(BY_HAND);
    }
    Err(Halt::Said(said))
}

fn is_same_folder(a: &str, b: &str) -> bool {
    let real = |path: &str| Path::new(path).canonicalize().ok();
    a == b || real(a).is_some_and(|a| real(b) == Some(a))
}

/// Refuses where the Bazhen that runs is of another install than the daemon's program `own`.
fn is_of_its_install(started: &DaemonStarted, own: &Path) -> Result<(), Halt> {
    let Some(its) = started.program.as_deref().map(Path::new) else {
        return Err(Halt::Said(format!(
            "The Bazhen that runs can't say where it was started from. {UNSTOPPED} To restart it: \
             {BY_HAND}"
        )));
    };
    let own = lasting(&own.canonicalize().unwrap_or_else(|_| own.to_owned()));
    if own == its {
        return Ok(());
    }
    let folder = |program: &Path| program.parent().unwrap_or(program).to_owned();
    let (its, own) = (folder(its), folder(&own));
    let shown = |path: &Path| printable(&path.to_string_lossy());
    Err(Halt::Said(format!(
        "Bazhen runs from {}, and this is the bazhen of {}. {UNSTOPPED} To restart it: {} restart. \
         To change to this one: {BY_HAND}",
        shown(&its),
        shown(&own),
        shown(&its.join("bazhen")),
    )))
}

/// What is read of `bazhen-daemon fits`, which may be another version's: `Fits`, and any word it has for
/// the database.
#[derive(Deserialize)]
pub(crate) struct Fits {
    pub(crate) version: String,
    holder: Vec<String>,
    pub(crate) database: Read,
    pub(crate) copy: Option<String>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub(crate) enum Read {
    Known(DatabaseFit),
    Unknown(String),
}

/// What the daemon's program `own` says of the database and the terminals here.
pub(crate) fn fits(own: &Path, settings: &Settings) -> Result<Fits, String> {
    let mut asked = Command::new(own);
    asked.arg("fits").stdin(Stdio::null());
    settings.give(&mut asked);
    let ran = asked.output().map_err(|why| why.to_string())?;
    if !ran.status.success() {
        return Err(String::from_utf8_lossy(&ran.stderr).into_owned());
    }
    serde_json::from_slice(&ran.stdout).map_err(|_| {
        "The installed Bazhen didn't say whether it can go on with what is here.".to_owned()
    })
}

/// All that is read of doctor's answer, which may be another version's.
#[derive(Deserialize)]
struct Doctor {
    holder: Option<Holders>,
}

#[derive(Deserialize)]
struct Holders {
    holders: Vec<Holder>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Holder {
    terminal_id: String,
    protocol: Vec<String>,
}

/// Refuses where the build that says `fits` shares no major with a terminal's holder. A daemon that
/// can't tell its terminals may be broken, which a restart is for: that is said, and it goes on.
fn goes_on_with_its_terminals(fits: &Fits, daemon: &Daemon, out: &mut Out) -> Result<(), Halt> {
    let Some(left) = left_behind(fits, daemon) else {
        out.err(&format!(
            "The open terminals couldn't be looked at, so whether {} can go on with them isn't known. \
             bazhen restarts all the same.",
            printable(&fits.version)
        ));
        return Ok(());
    };
    if left.is_empty() {
        return Ok(());
    }
    Err(Halt::Said(format!(
        "{} can't go on with these terminals:\n{}\n{UNSTOPPED}",
        printable(&fits.version),
        left.join("\n")
    )))
}

/// The terminals that the build which says `fits` can't go on with, a line each; none where the daemon
/// can't tell what terminals it has.
pub(crate) fn left_behind(fits: &Fits, daemon: &Daemon) -> Option<Vec<String>> {
    let doctor = daemon.get::<Doctor>("/v1/daemon/doctor", CALL).ok()?;
    let major = |version: &String| version.split_once('.').map(|(major, _)| major.to_owned());
    let own: Vec<_> = fits.holder.iter().filter_map(major).collect();
    let holders = doctor.holder.map_or_else(Vec::new, |holder| holder.holders);
    let is_left = |holder: &&Holder| {
        let mut its = holder.protocol.iter().filter_map(major);
        !its.any(|major| own.contains(&major))
    };
    let left = holders.iter().filter(is_left);
    Some(
        left.map(|holder| format!("  {}", printable(&holder.terminal_id)))
            .collect(),
    )
}

/// The second process: the stop, the start and a look at whether what started stays. Where the first
/// found that `none_ran`, nothing was asked of one that runs now, so that one is left alone.
fn again(
    daemon: &Daemon,
    inputs: &homes::Inputs,
    none_ran: bool,
    out: &mut Out,
) -> Result<Exit, Failed> {
    let socket = daemon.socket();
    let before = match daemon.version() {
        Ok(version) => Some(version),
        Err(Failed::NotRunning) => None,
        Err(failed) => return Err(failed),
    };
    if none_ran && before.is_some() {
        out.err(&format!("Bazhen has started meanwhile. {UNSTOPPED}"));
        return Ok(Exit::Failed);
    }
    if before.is_some()
        && let Some(exit) = stays_up(daemon, inputs, out)?
    {
        return Ok(exit);
    }
    let ran = by_the_path_that_lasts()
        .map_err(|why| Down::unrun(&why))
        .and_then(|bazhen| starts(&bazhen, &socket));
    let said = match ran {
        Ok(said) => said,
        Err(why) => return Ok(down(&why.said, &socket, out)),
    };
    let after = daemon.version()?;
    let at = service::page(daemon).map_or_else(String::new, |page| format!(", at {page}"));
    out.line(&match before {
        None => format!("bazhen wasn't running, and is now{at}"),
        Some(before) if before == after => {
            format!("bazhen restarted{at}; agents and shells keep running")
        }
        Some(before) => format!(
            "bazhen restarted, {} in place of {}{at}; agents and shells keep running",
            printable(&after),
            printable(&before)
        ),
    });
    // Its first line says that it runs.
    for line in said.lines().skip(1) {
        out.line(line);
    }
    Ok(Exit::Done)
}

/// Tells the Bazhen that runs to stop, and waits for its end; how the command ends where it doesn't, as was
/// said.
pub(crate) fn stays_up(
    daemon: &Daemon,
    inputs: &homes::Inputs,
    out: &mut Out,
) -> Result<Option<Exit>, Failed> {
    let socket = daemon.socket();
    let mut said = Out::keeping();
    let service = Service::of(&socket, inputs, std::env::vars_os().collect());
    let its_process = service::answering(&socket);
    match tell_to_stop(daemon, service.as_ref(), inputs, &mut said) {
        Ok(Told::Not(exit)) if exit.code() != 0 => {
            for line in said.kept().unwrap_or_default() {
                out.err(&line);
            }
            Ok(Some(Exit::Failed))
        }
        Ok(Told::Not(_)) => Ok(None),
        // It may have taken a stop it didn't answer. From here on every way leads to a start.
        Ok(Told::ToStop) | Err(Failed::NotRunning) => {
            if is_gone(Path::new(&socket), its_process, ENDS_WITHIN) {
                return Ok(None);
            }
            out.err(TOO_LONG);
            Ok(Some(Exit::Failed))
        }
        Err(failed) => Err(failed),
    }
}

/// Why a Bazhen that was started doesn't run; nothing where its start has said it.
pub(crate) struct Down {
    pub(crate) said: String,
    /// Whether it had answered.
    pub(crate) answered: bool,
}

impl Down {
    /// One that nothing is known of.
    pub(crate) fn unsaid() -> Self {
        Self {
            said: String::new(),
            answered: false,
        }
    }

    pub(crate) fn after_it_answered() -> Self {
        Self {
            said: "It answered, then ended.".to_owned(),
            answered: true,
        }
    }

    fn unrun(why: &std::io::Error) -> Self {
        Self {
            said: format!("bazhen can't run itself: {why}"),
            answered: false,
        }
    }
}

/// Starts the Bazhen of the program `bazhen`, sees whether it stays, and gives what its start said.
pub(crate) fn starts(bazhen: &Path, socket: &str) -> Result<String, Down> {
    let ran = Command::new(bazhen)
        .arg("start")
        .env_remove("BAZHEN_SOCKET")
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|why| Down::unrun(&why))?;
    let said = String::from_utf8_lossy(&ran.stdout).into_owned();
    if !ran.status.success() {
        return Err(Down {
            said: said.trim_end().to_owned(),
            answered: false,
        });
    }
    if stayed(socket, STAYS) {
        return Ok(said);
    }
    Err(Down::after_it_answered())
}

/// Waits, for at most `limit`, until the process `told` to stop is gone, whatever it answers until then:
/// it let go of its lock, or another answers in its place.
fn is_gone(socket: &Path, told: Option<u32>, limit: Duration) -> bool {
    let begun = Instant::now();
    loop {
        let another = || {
            let now = service::answering(&socket.to_string_lossy());
            told.is_some() && now.is_some() && now != told
        };
        if presence(socket) == Presence::Absent || another() {
            return true;
        }
        if begun.elapsed() >= limit {
            return false;
        }
        sleep(POLL);
    }
}

fn by_the_path_that_lasts() -> std::io::Result<PathBuf> {
    program().map(|program| lasting(&program))
}

/// Whether the process that answers on `socket` is the same one for as long as `stays`.
pub(crate) fn stayed(socket: &str, stays: Duration) -> bool {
    let begun = Instant::now();
    let first = service::answering(socket);
    while first.is_some() && begun.elapsed() < stays {
        sleep(POLL);
        if service::answering(socket) != first {
            return false;
        }
    }
    first.is_some()
}

/// Says `why` it didn't start, and what is left to do where none runs.
fn down(why: &str, socket: &str, out: &mut Out) -> Exit {
    if !why.is_empty() {
        out.err(why);
    }
    if presence(Path::new(socket)) == Presence::Absent {
        out.err(
            "bazhen isn't running now. Agents and shells run on. Once that is put right: bazhen \
             start",
        );
    }
    Exit::Failed
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::os::unix::process::ExitStatusExt as _;

    use super::*;
    use crate::testing::{Dir, hold};

    const SHORT: Duration = Duration::from_millis(300);

    #[test]
    fn gives_up_on_one_that_never_ends_and_takes_another_in_its_place_for_its_end() {
        let dir = Dir::new("restart-gone");
        let socket = dir.socket();
        let lock = hold(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let its = Some(std::process::id());
        let begun = Instant::now();
        assert!(!is_gone(&socket, its, SHORT));
        assert!(begun.elapsed() >= SHORT);
        assert!(is_gone(&socket, Some(1), SHORT), "another process answers");
        drop((listener, lock));
        assert!(is_gone(&socket, its, SHORT));
    }

    #[test]
    fn ends_as_the_second_process_and_says_what_to_do_where_that_was_cut_short() {
        let mut out = Out::keeping();
        assert_eq!(
            ended(ExitStatus::from_raw(3 << 8), "restart", &mut out),
            Exit::Code(3)
        );
        assert_eq!(
            ended(ExitStatus::from_raw(9), "restart", &mut out),
            Exit::Failed
        );
        let said = out.kept().unwrap_or_default();
        assert_eq!(
            said,
            [
                "bazhen restart was ended before it was through. To see whether Bazhen runs: bazhen status"
            ]
        );
    }
}
