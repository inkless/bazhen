//! `bazhen restart`: the Bazhen that runs is stopped and started again with the home and the settings it
//! had, whatever this terminal has. All that can be known beforehand is asked before anything stops.
//! From the stop on, a second process in a session of its own does the work: this one may be a command
//! in a terminal that goes with the connection it came over.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use bazhen_client::layout::program;
use bazhen_client::paths::{self as homes, LOCK_WAIT};
use bazhen_install::lasting::lasting;
use bazhen_protocol::daemon::{DaemonStarted, DatabaseFit, Fits, STARTED_WITH};
use serde::Deserialize;

use crate::Exit;
use crate::absent::{Presence, presence, unanswering_text, unbound_text};
use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::daemon_verbs::{daemon_path, stop};
use crate::fmt::printable;
use crate::out::Out;
use crate::paths::{Socket, same_socket};
use crate::service::{self, Service};

/// The word by which the first process starts the second.
pub(crate) const ON: &str = "run";
const POLL: Duration = Duration::from_millis(100);
/// How long the new one has to be the same process before it counts as started.
const STAYS: Duration = Duration::from_secs(5);

const UNSTOPPED: &str = "Nothing was stopped.";
const BY_HAND: &str = "bazhen stop, then bazhen start";

/// Why nothing was stopped.
enum Halt {
    Said(String),
    Failed(Failed),
}

impl From<Failed> for Halt {
    fn from(failed: Failed) -> Self {
        Self::Failed(failed)
    }
}

/// What of the running Bazhen's environment is given to the one that takes its place: each of
/// [`STARTED_WITH`] as it has it, or none. Without a running one it is this terminal's.
struct Settings(Option<DaemonStarted>);

impl Settings {
    fn give(&self, command: &mut Command) {
        let Some(started) = &self.0 else { return };
        for name in STARTED_WITH {
            let its = started.settings.entries().iter().find(|(n, _)| n == name);
            match its {
                Some((_, value)) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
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
    if p.word(1) == Some(ON) {
        return again(daemon, inputs, STAYS, out);
    }
    let settings = match checked(socket, daemon, inputs, out) {
        Ok(Some(settings)) => settings,
        Ok(None) => return Ok(Exit::Failed),
        Err(Halt::Said(why)) => {
            out.err(&why);
            return Ok(Exit::Failed);
        }
        Err(Halt::Failed(failed)) => return Err(failed),
    };
    let second = program().and_then(|program| {
        let mut second = Command::new(program);
        second.args(["restart", ON]).stdin(Stdio::null());
        settings.give(&mut second);
        second.env("BAZHEN_SOCKET", &socket.path);
        bazhen_pid::leads_a_session(&mut second);
        second.status()
    });
    match second {
        Ok(status) => {
            let code = status.code().and_then(|code| u8::try_from(code).ok());
            Ok(code.map_or(Exit::Failed, Exit::Code))
        }
        Err(why) => {
            out.err(&format!("bazhen can't run itself: {why}. {UNSTOPPED}"));
            Ok(Exit::Failed)
        }
    }
}

/// The settings to start again with, once nothing is known that would keep the installed Bazhen from
/// taking over; none where it was said why it isn't there.
fn checked(
    socket: &Socket,
    daemon: &Daemon,
    inputs: &homes::Inputs,
    out: &mut Out,
) -> Result<Option<Settings>, Halt> {
    let running = if runs(Path::new(&socket.path), daemon)? {
        Some((daemon.version()?, started(daemon)?))
    } else {
        elsewhere(socket, inputs)?;
        None
    };
    let Some(own) = daemon_path("bazhen restart", out) else {
        return Ok(None);
    };
    let (before, started) = running.unzip();
    if let Some(started) = &started {
        is_of_its_install(started, &own)?;
    }
    let settings = Settings(started);
    let halt = |why: String| Halt::Said(format!("{}\n{UNSTOPPED}", why.trim_end()));
    service::settings_hold(&own, |check| settings.give(check)).map_err(halt)?;
    let fits = fits(&own, &settings).map_err(halt)?;
    if fits.database == DatabaseFit::TooNew {
        let newer = before.as_deref().unwrap_or("a newer one");
        return Err(Halt::Said(format!(
            "Bazhen {} is installed, and can't open the database that {} changed. {UNSTOPPED}",
            printable(&fits.version),
            printable(newer)
        )));
    }
    if before.is_some() {
        goes_on_with_its_terminals(&fits, daemon)?;
    }
    Ok(Some(settings))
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
    match daemon.get("/v1/daemon/started", CALL) {
        Err(Failed::Rejected(rejection)) if rejection.status == 404 => Err(Halt::Said(format!(
            "This Bazhen is older than bazhen restart. This once: {BY_HAND}."
        ))),
        answered => Ok(answered?),
    }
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

/// What the daemon's program `own` says of the database and the terminals here.
fn fits(own: &Path, settings: &Settings) -> Result<Fits, String> {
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
/// can't tell its terminals may be broken, which a restart is for.
fn goes_on_with_its_terminals(fits: &Fits, daemon: &Daemon) -> Result<(), Halt> {
    let Ok(doctor) = daemon.get::<Doctor>("/v1/daemon/doctor", CALL) else {
        return Ok(());
    };
    let major = |version: &String| version.split_once('.').map(|(major, _)| major.to_owned());
    let own: Vec<_> = fits.holder.iter().filter_map(major).collect();
    let holders = doctor.holder.map_or_else(Vec::new, |holder| holder.holders);
    let left: Vec<_> = holders
        .iter()
        .filter(|holder| {
            !holder
                .protocol
                .iter()
                .filter_map(major)
                .any(|m| own.contains(&m))
        })
        .map(|holder| format!("  {}", printable(&holder.terminal_id)))
        .collect();
    if left.is_empty() {
        return Ok(());
    }
    Err(Halt::Said(format!(
        "{} can't go on with these terminals:\n{}\n{UNSTOPPED}",
        printable(&fits.version),
        left.join("\n")
    )))
}

/// The second process: the stop, the start and a look at whether what started `stays`.
fn again(
    daemon: &Daemon,
    inputs: &homes::Inputs,
    stays: Duration,
    out: &mut Out,
) -> Result<Exit, Failed> {
    let socket = daemon.socket();
    let before = match daemon.version() {
        Ok(version) => Some(version),
        Err(Failed::NotRunning) => None,
        Err(failed) => return Err(failed),
    };
    if before.is_some() {
        let mut said = Out::keeping();
        let service = Service::of(&socket, inputs, std::env::vars_os().collect());
        let stopped = stop(daemon, service.as_ref(), inputs, &mut said)?;
        // One that was told to stop and only takes long is waited for by the start.
        if stopped.code() != 0 && daemon.answers().unwrap_or(true) {
            for line in said.kept().unwrap_or_default() {
                out.err(&line);
            }
            return Ok(Exit::Failed);
        }
    }
    let ran = by_the_path_that_lasts().and_then(|bazhen| {
        Command::new(bazhen)
            .arg("start")
            .env_remove("BAZHEN_SOCKET")
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .output()
    });
    let said = match ran {
        Ok(ran) if ran.status.success() => String::from_utf8_lossy(&ran.stdout).into_owned(),
        Ok(ran) => {
            let said = String::from_utf8_lossy(&ran.stdout).into_owned();
            return Ok(down(said.trim_end(), &socket, out));
        }
        Err(why) => {
            return Ok(down(
                &format!("bazhen can't run itself: {why}"),
                &socket,
                out,
            ));
        }
    };
    if !stayed(&socket, stays) {
        return Ok(down("It answered, then ended.", &socket, out));
    }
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

fn by_the_path_that_lasts() -> std::io::Result<PathBuf> {
    program().map(|program| lasting(&program))
}

/// Whether the process that answers on `socket` is the same one for as long as `stays`.
fn stayed(socket: &str, stays: Duration) -> bool {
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
