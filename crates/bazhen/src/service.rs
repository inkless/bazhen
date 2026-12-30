//! `bazhen service`: Bazhen as a service of the person's account, which Linux starts with the
//! computer; and how `bazhen start` and `bazhen stop` go through it where it is installed.
//!
//! The service is one Bazhen's: the one whose home gives the socket the command is for, and whose
//! program the unit names. Any other is started and stopped as if there were no service.

use std::ffi::OsString;
use std::io::{self, IsTerminal as _};
use std::os::fd::AsFd as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use bazhen_client::layout::program;
use bazhen_client::paths::{self as homes, Paths};
use bazhen_install::lasting::{lasting, leads_to};
use bazhen_protocol::agents::CallerResponse;
use bazhen_protocol::daemon::{AppStart, HealthResponse};
use bazhen_service::hand_over::{CHOSE_PORT, FELL_BACK, LOG, become_daemon};
use bazhen_service::systemd::{Error, Shown, State, Systemd, in_service, runtime_folder};
use bazhen_service::unit::{self, CARRIED, FORM, Found, Unit};

use crate::absent::{Presence, presence, unanswering_text, unbound_text};
use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::daemon_verbs::{self, daemon_path};
use crate::fmt::printable;
use crate::out::Out;
use crate::paths::{Socket, same_socket};
use crate::{Exit, paths};

pub(crate) const SERVICE_USAGE: &str = "usage: bazhen service <install | remove | status> [--home <dir>] [--port <port>]
install has this computer start Bazhen by itself, as a service of your account, and starts it again if
it crashes: on Linux with systemd. It writes one file, ~/.config/systemd/user/bazhen.service, needs no
password and ends no agent or shell. bazhen start and bazhen stop then go through the service. It
starts before you log in only with lingering on, a setting of your account: install asks a person at a
terminal about it, and never changes it without their yes. An agent may run install and remove.
remove takes the service away; Bazhen runs on until it is stopped. status says whether there is one,
whether Bazhen runs as it, and which Bazhen it starts.";

/// How long a start waits for Bazhen to answer, and after how long it says that it still does: as a
/// start by hand.
const GIVE_UP_AFTER: Duration = Duration::from_secs(120);
const NOTICE_AFTER: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(200);
/// How long a stop waits for a Bazhen that is about to start again.
const COMES_BACK_WITHIN: Duration = Duration::from_secs(20);
const LOG_TAIL_LINES: usize = 20;

const ON_A_MAC: &str = "On a Mac, Bazhen can't start with the computer yet.";
const NO_SYSTEMD: &str = "This needs systemd running services for your account, and it isn't here.";
const UNCHANGED: &str = "Nothing was changed.";
const LATER: &str = "The service takes over at the next `bazhen stop` and `bazhen start`.";
const NONE: &str = "service: none. After a restart of this computer, run `bazhen start`, or once \
                    `bazhen service install`";
const NONE_OVER_SSH: &str = "service: none, and Bazhen was started from an ssh login. `bazhen \
                             service install` makes it independent of that";
/// What a user's systemd listens on, in their runtime folder.
const MANAGER: &str = "systemd/private";
const GONE: &str =
    "The service starts a Bazhen that isn't there any more. Run bazhen service install.";
const LINGERS_NOT: &str =
    "One thing is missing: this computer starts your services only when you log in,
and ends them after you log out. \"Lingering\" changes that. It counts for your
whole account, not only for Bazhen.";

/// Where the unit is, on a Linux computer, and the systemd that reads it.
struct Here {
    /// The person's home folder.
    home: PathBuf,
    uid: u32,
    file: PathBuf,
    /// Where the unit's copy is for a Bazhen that runs on after `remove`: a folder emptied when the
    /// computer restarts.
    copy: PathBuf,
    /// Where the manager is, and the socket of a Bazhen it starts for the usual home.
    runtime: PathBuf,
    systemd: Systemd,
    /// The environment of the command it is looked at for.
    env: Vec<(OsString, OsString)>,
}

impl Here {
    /// None on a system that has no systemd at all, and where the home folder isn't known.
    fn of(inputs: &homes::Inputs, env: Vec<(OsString, OsString)>) -> Option<Self> {
        let home = PathBuf::from(&inputs.home);
        if std::env::consts::OS != "linux" || !home.is_absolute() {
            return None;
        }
        let units = Path::new("systemd/user").join(bazhen_service::NAME);
        let runtime = runtime_folder(&env, inputs.uid);
        Some(Self {
            file: home.join(".config").join(&units),
            copy: runtime.join(&units),
            runtime,
            systemd: Systemd::of(env.clone(), inputs.uid),
            uid: inputs.uid,
            home,
            env,
        })
    }

    fn var(&self, name: &str) -> Option<String> {
        let (_, value) = self.env.iter().find(|(named, _)| named == name)?;
        value.to_str().map(str::to_owned)
    }

    /// `path` as a person writes it, `~` for their home folder.
    fn short(&self, path: &Path) -> String {
        let short = path.strip_prefix(&self.home).map_or_else(
            |_| path.display().to_string(),
            |rest| format!("~/{}", rest.display()),
        );
        printable(&short)
    }

    fn not_ours(&self) -> String {
        format!(
            "{} is there and Bazhen didn't write it.",
            self.short(&self.file)
        )
    }

    /// The places of the home `unit` starts Bazhen for, as that Bazhen finds them: its manager
    /// always gives it the runtime folder, which this environment may lack, as after `su`.
    fn places_of(&self, unit: &Unit) -> Option<Paths> {
        let inputs = homes::Inputs::of(None, self.uid, |name| match name {
            "XDG_RUNTIME_DIR" => self.runtime.to_str().map(str::to_owned),
            name if CARRIED.contains(&name) => unit.variable(name).map(str::to_owned),
            name => self.var(name),
        });
        homes::resolve(&inputs).ok()
    }

    /// The places of the service `unit`, where it is another Bazhen's than the one a command on
    /// `socket` is for: the Bazhen that `BAZHEN_SOCKET` names, or else the home's.
    fn anothers(&self, unit: &Unit, socket: &Socket, inputs: &homes::Inputs) -> Option<Paths> {
        let its = self.places_of(unit)?;
        let same = if socket.from_env {
            same_socket(&its.socket, &socket.path)
        } else {
            // Compared as sockets are, by the folder it is in however that is reached.
            homes::resolve(inputs).is_ok_and(|homes| same_socket(&its.data, &homes.data))
        };
        (!same).then_some(its)
    }

    /// That the service is another Bazhen's, which keeps its data in `its`, and how to remove it.
    fn is_anothers(&self, unit: &Unit, its: &Paths, socket: &Socket) -> String {
        format!(
            "The service here starts another Bazhen, which keeps its data in {}. To take that one \
             away: {}",
            self.short(Path::new(&its.data)),
            removal_of(unit, socket)
        )
    }
}

/// The variables among [`CARRIED`] that say where a home is.
const PLACES: [&str; 5] = [
    "BAZHEN_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
];

/// `name` as this environment gives it, if it does.
fn given(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// The command that removes the service `unit` from where this one runs, whose home is another.
fn removal_of(unit: &Unit, socket: &Socket) -> String {
    let (mut unset, mut set) = (Vec::new(), Vec::new());
    for name in PLACES {
        match unit.variable(name) {
            None if std::env::var_os(name).is_some() => unset.push(format!("-u {name}")),
            Some(value) if given(name).as_deref() != Some(value) => {
                set.push(format!("{name}={}", shell_word(value)));
            }
            _ => {}
        }
    }
    if socket.from_env {
        set.push("BAZHEN_SOCKET=".to_owned());
    }
    let env = (!unset.is_empty()).then(|| "env".to_owned());
    let words = env.into_iter().chain(unset).chain(set);
    let words = words.chain(["bazhen service remove".to_owned()]);
    printable(&words.collect::<Vec<_>>().join(" "))
}

/// `text` as a shell reads one word of it.
pub(crate) fn shell_word(text: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "/._-+:,@".contains(c);
    if text.chars().all(is_plain) {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The process of the Bazhen that answers on `socket`.
pub(crate) fn answering(socket: &str) -> Option<u32> {
    let peer = UnixStream::connect(socket).and_then(|to| bazhen_pid::peer_pid(to.as_fd()));
    u32::try_from(peer.ok()?.as_raw_pid()).ok()
}

/// Whether the Bazhen that answers on `socket` is the process `pid`.
fn answers_as(pid: Option<u32>, socket: &str) -> bool {
    let peer = answering(socket);
    peer.is_some() && peer == pid
}

/// Why the Bazhen that answers on `socket` mustn't be stopped now: it is the service, and systemd,
/// whose unit has no file any more, would end what else is in its cgroup with it, a shell without a
/// scope of its own among them. Systemd is asked only of a Bazhen in that cgroup.
pub(crate) fn takes_shells_along(socket: &str, inputs: &homes::Inputs) -> Option<&'static str> {
    let here = Here::of(inputs, std::env::vars_os().collect())?;
    let pid = answering(socket).filter(|pid| in_service(*pid))?;
    let has_file = match here.systemd.show() {
        // One started in a shell of the service's that has no scope: systemd doesn't watch it.
        Ok(shown) if shown.pid != Some(pid) => true,
        Ok(shown) => shown.file.is_some_and(|file| file.exists()),
        Err(_) => here.file.exists() || here.copy.exists(),
    };
    (!has_file).then_some(
        "Bazhen runs as a service whose file is gone, so a stop could end your agents and shells \
         too. Nothing was stopped. Run `bazhen service remove` first, then `bazhen stop`.",
    )
}

/// The service of the Bazhen a command is for.
pub(crate) struct Service {
    here: Here,
    unit: Unit,
    form: u32,
    paths: Paths,
}

/// How `bazhen start` starts Bazhen.
pub(crate) enum Way {
    /// Itself, saying this after it.
    ByHand(Option<String>),
    Through(Box<Service>),
}

impl Service {
    /// The service of the Bazhen on `socket`, if its unit is there: a look at one file.
    pub(crate) fn of(
        socket: &str,
        inputs: &homes::Inputs,
        env: Vec<(OsString, OsString)>,
    ) -> Option<Self> {
        let here = Here::of(inputs, env)?;
        let Ok(Found::Ours(unit, form)) = unit::found(&here.file) else {
            return None;
        };
        let paths = here.places_of(&unit)?;
        same_socket(&paths.socket, socket).then_some(Self {
            here,
            unit,
            form,
            paths,
        })
    }

    /// The service that a `bazhen start` of the Bazhen on `socket`, which is down by then, goes through
    /// with `inputs` and `env`.
    pub(crate) fn starting(
        socket: &str,
        inputs: &homes::Inputs,
        env: Vec<(OsString, OsString)>,
    ) -> Option<Self> {
        let service = Self::of(socket, inputs, env)?;
        let homes = homes::resolve(inputs).ok()?;
        let port = service.here.var("BAZHEN_PORT");
        let passed_over = service.passed_over(port.as_deref(), Some(&homes));
        passed_over.is_none().then_some(service)
    }

    /// The folder its Bazhen has its data in.
    pub(crate) fn data(&self) -> &str {
        &self.paths.data
    }

    /// The command that removes it, for the terminal of a command on `socket`.
    pub(crate) fn removal(&self, socket: &Socket) -> String {
        removal_of(&self.unit, socket)
    }

    /// Whether a Bazhen that doesn't answer will, with nobody starting it.
    pub(crate) fn comes_back(&self) -> bool {
        self.here.systemd.show().is_ok_and(|shown| {
            matches!(
                shown.state,
                State::Restarting | State::Starting | State::Running | State::Stopping
            )
        })
    }

    /// The process systemd takes for it, while there is one.
    pub(crate) fn process(&self) -> Option<u32> {
        self.here.systemd.show().ok()?.pid
    }

    /// Whether a `stop` that began at `begun` has waited for that long enough.
    pub(crate) fn overdue(begun: Instant) -> bool {
        begun.elapsed() >= COMES_BACK_WITHIN
    }

    /// What a `stop` says once it has.
    pub(crate) fn waited_in_vain() -> String {
        format!(
            "Waited {} s for the bazhen that the service is starting.",
            COMES_BACK_WITHIN.as_secs()
        )
    }

    /// What this start was given that the service has otherwise, each as `another port`: the
    /// `port`, and the variables of `homes`, whose own are named where they lead elsewhere.
    fn otherwise(&self, port: Option<&str>, homes: &Paths) -> Vec<String> {
        let its = &self.paths;
        let given = |name: &str| self.here.var(name).filter(|value| !value.is_empty());
        let differs = |name: &str| {
            let place = match name {
                "BAZHEN_PORT" => return port.is_some_and(|p| Some(p) != self.unit.variable(name)),
                "BAZHEN_HOME" => return false,
                "XDG_CONFIG_HOME" => (&homes.config, &its.config),
                "XDG_DATA_HOME" => (&homes.data, &its.data),
                "XDG_STATE_HOME" => (&homes.state, &its.state),
                "XDG_CACHE_HOME" => (&homes.cache, &its.cache),
                _ => {
                    let given = given(name);
                    return given.is_some_and(|v| Some(v.as_str()) != self.unit.variable(name));
                }
            };
            given(name).is_some() && place.0 != place.1
        };
        let names = CARRIED.iter().filter(|name| differs(name));
        names
            .map(|name| match *name {
                "BAZHEN_PORT" => "another port".to_owned(),
                name if self.unit.variable(name).is_none() => format!("no {name}"),
                name => format!("another {name}"),
            })
            .collect()
    }

    /// Why this start isn't the service's, though the service is this Bazhen's.
    fn passed_over(&self, port: Option<&str>, homes: Option<&Paths>) -> Option<String> {
        let named = Path::new(&self.unit.program);
        if !program().is_ok_and(|program| leads_to(named, &program)) {
            return Some(if named.exists() {
                let named = self.here.short(named);
                format!("The service starts another Bazhen: {named}")
            } else {
                GONE.to_owned()
            });
        }
        let without = "This start went without the service";
        let otherwise = homes.map_or_else(Vec::new, |homes| self.otherwise(port, homes));
        if !otherwise.is_empty() {
            return Some(format!("{without}, which has {}.", otherwise.join(" and ")));
        }
        let reached = self.here.systemd.show().is_ok();
        (!reached).then(|| format!("{without}, as systemd can't be reached from here."))
    }

    /// Has systemd start it, and waits until it answers. What there is to say besides is returned, or
    /// why it doesn't run.
    fn bring_up(&self, daemon: &Daemon) -> Result<Up, String> {
        let systemd = &self.here.systemd;
        let mut said = Vec::new();
        if self.form < FORM {
            let renewed = self.unit.write(&self.here.file).map_err(|e| e.to_string());
            renewed.and_then(|()| systemd.reload().map_err(|e| e.to_string()))?;
            said.push("The service's file was brought up to date.".to_owned());
        }
        let log = Path::new(&self.paths.state).join(LOG);
        let from = log.metadata().map_or(0, |at| at.len());
        systemd.start().map_err(|e| e.to_string())?;
        self.wait(daemon, &log)?;
        // Another start's may have come first.
        let pid = systemd.show().ok().and_then(|shown| shown.pid);
        Ok(Up {
            said,
            is_service: answers_as(pid, &self.paths.socket),
            log: added(&log, from),
        })
    }

    /// Waits until Bazhen answers, or won't.
    fn wait(&self, daemon: &Daemon, log: &Path) -> Result<(), String> {
        let begun = Instant::now();
        let mut noticed = false;
        loop {
            // Read before the look at the socket: another start's Bazhen may answer as this one ends.
            let state = self.here.systemd.show().map(|shown| shown.state);
            if matches!(daemon.answers(), Ok(true)) {
                return Ok(());
            }
            let ended = match state {
                Ok(State::Refused) => Some("bazhen's daemon refused to start"),
                Ok(State::GaveUp) => {
                    Some("bazhen crashed four times in a minute, so it stays down")
                }
                // One that found another at its start ends, and that one may yet answer.
                Ok(State::Stopped)
                    if presence(Path::new(&self.paths.socket)) == Presence::Absent =>
                {
                    Some("bazhen's daemon ended before it answered")
                }
                _ => None,
            };
            if let Some(ended) = ended {
                return Err(format!("{ended}; {}", tail(log)));
            }
            if begun.elapsed() >= GIVE_UP_AFTER {
                return Err(format!(
                    "bazhen did not start within {GIVE_UP_AFTER:?}, and may yet answer (`bazhen \
                     status` says); {}",
                    tail(log)
                ));
            }
            if !noticed && begun.elapsed() >= NOTICE_AFTER {
                noticed = true;
                Out::default().err(&format!(
                    "bazhen is still starting after {NOTICE_AFTER:?}; it waits up to \
                     {GIVE_UP_AFTER:?}"
                ));
            }
            sleep(POLL);
        }
    }

    /// `bazhen start` through the service.
    pub(crate) fn start(&self, daemon: &Daemon, out: &mut Out) -> Exit {
        let up = match self.bring_up(daemon) {
            Ok(up) => up,
            Err(why) => {
                out.err(&why);
                return Exit::Failed;
            }
        };
        for line in &up.said {
            out.line(line);
        }
        out.line(&match page(daemon) {
            Some(page) => format!("bazhen is running at {page}"),
            None => "bazhen is running".to_owned(),
        });
        if let Some(port) = up.port() {
            out.line(&port);
        }
        up.warn(out);
        Exit::Done
    }

    /// The same for the desktop app, whose own start, `answer`, then finds Bazhen running and tells
    /// where. What the app reads is as after a start by hand: this start started it, and where it
    /// keeps its data is known.
    pub(crate) fn start_for_app(
        &self,
        daemon: &Daemon,
        answer: &mut Command,
        out: &mut Out,
    ) -> Exit {
        let up = match self.bring_up(daemon) {
            Ok(up) => up,
            Err(why) => {
                out.err(&why);
                return Exit::Failed;
            }
        };
        let ran = match answer.stderr(Stdio::inherit()).output() {
            Ok(ran) => ran,
            Err(why) => {
                out.err(&format!("can't ask where bazhen answers: {why}"));
                return Exit::Failed;
            }
        };
        let text = String::from_utf8_lossy(&ran.stdout);
        out.line(&self.told(text.trim_end()));
        if let Some(port) = up.port() {
            out.err(&port);
        }
        up.warn(out);
        let code = ran.status.code().and_then(|code| u8::try_from(code).ok());
        code.map_or(Exit::Failed, Exit::Code)
    }

    /// What the app is told, from what its start said of a Bazhen it found running. One on another
    /// socket, as another home's, is as that start said.
    fn told(&self, text: &str) -> String {
        let Ok(mut told) = serde_json::from_str::<AppStart>(text) else {
            return text.to_owned();
        };
        if !same_socket(&told.socket, &self.paths.socket) {
            return text.to_owned();
        }
        told.already = false;
        told.data_folder = Some(self.paths.data.clone());
        serde_json::to_string(&told).unwrap_or_else(|_| text.to_owned())
    }
}

/// How `bazhen start` with `port` starts the Bazhen of `daemon`: through the service where that is
/// its own, nothing answers yet, and systemd can be reached.
pub(crate) fn way(
    daemon: &Daemon,
    inputs: &homes::Inputs,
    env: Vec<(OsString, OsString)>,
    port: Option<&str>,
    for_app: bool,
) -> Way {
    let socket = daemon.socket();
    let Some(service) = Service::of(&socket, inputs, env) else {
        return Way::ByHand(None);
    };
    // A start by hand says what it finds there.
    let nothing_there = matches!(daemon.answers(), Ok(false))
        && !matches!(presence(Path::new(&socket)), Presence::Unanswering(_));
    // The app looks for the home by the login shell, which may not name the one the unit does.
    if !nothing_there || for_app && service.unit.variable("BAZHEN_HOME").is_some() {
        return Way::ByHand(None);
    }
    // The app's start is given no settings: its login shell's are looked for by the daemon.
    let homes = homes::resolve(inputs).ok().filter(|_| !for_app);
    match service.passed_over(port, homes.as_ref()) {
        None => Way::Through(Box::new(service)),
        // The app shows what is said.
        Some(why) => Way::ByHand((!for_app).then_some(why)),
    }
}

/// A Bazhen that came up when the service was started.
struct Up {
    said: Vec<String>,
    /// Whether it is the service, and not one another start brought up at that moment.
    is_service: bool,
    /// What its log has of this start.
    log: String,
}

impl Up {
    fn logged(&self, begins: &str) -> Option<String> {
        let mut lines = self.log.lines().rev();
        lines
            .find_map(|line| line.strip_prefix(begins))
            .map(printable)
    }

    /// What it says of the port it chose, if it did.
    fn port(&self) -> Option<String> {
        self.logged(CHOSE_PORT)
    }

    /// Warns of a login shell that gave no environment.
    fn warn(&self, out: &mut Out) {
        if let Some(why) = self.logged(FELL_BACK) {
            out.err(&format!(
                "warning: your login shell gave no environment: {why}\n  once it does, run `bazhen \
                 env refresh`"
            ));
        }
    }
}

/// What was added to `log` past `from`; nothing where it can't be read.
fn added(log: &Path, from: u64) -> String {
    let bytes = std::fs::read(log).unwrap_or_default();
    let from = usize::try_from(from).unwrap_or(usize::MAX);
    String::from_utf8_lossy(bytes.get(from..).unwrap_or_default()).into_owned()
}

/// `log`, named, then its last lines.
fn tail(log: &Path) -> String {
    let bytes = std::fs::read(log).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let last = lines
        .get(lines.len().saturating_sub(LOG_TAIL_LINES)..)
        .unwrap_or_default();
    format!("{} ends:\n{}", log.display(), last.join("\n"))
}

/// Where the Bazhen that answers has its page.
pub(crate) fn page(daemon: &Daemon) -> Option<String> {
    let health: HealthResponse = daemon.get("/v1/health", CALL).ok()?;
    health.page.as_deref().map(printable)
}

/// The verbs of `bazhen service`, for the Bazhen on `socket`.
pub(crate) fn run(
    p: &Parsed,
    socket: &Socket,
    daemon: &Daemon,
    inputs: &paths::Inputs,
    out: &mut Out,
) -> Result<Exit, Failed> {
    let status = p.word(1) == Some("status");
    let refused = |why: &str, out: &mut Out| {
        if status {
            out.line(why);
            return Ok(Exit::Done);
        }
        out.err(&format!("{why} {UNCHANGED}"));
        Ok(Exit::Failed)
    };
    if let Some(why) = never_on(std::env::consts::OS) {
        return refused(why, out);
    }
    let Some(here) = Here::of(&inputs.paths, std::env::vars_os().collect()) else {
        return refused(NO_SYSTEMD, out);
    };
    let found = match unit::found(&here.file) {
        Ok(found) => found,
        Err(why) => {
            let file = here.short(&here.file);
            return refused(&format!("{file} can't be read: {why}."), out);
        }
    };
    if status {
        return Ok(says(&here, &found, daemon, (socket, &inputs.paths), out));
    }
    let shown = match here.systemd.show() {
        Ok(shown) => shown,
        Err(Error::Absent(_)) => return refused(NO_SYSTEMD, out),
        Err(why) => return refused(&format!("{why}."), out),
    };
    if found == Found::Theirs {
        // Without its file, a stop of a service that runs would end all it ever started.
        let first = if is_up(shown.state) {
            "It runs now: run `bazhen stop` first, then move the file away"
        } else {
            "Move it away"
        };
        let theirs = format!("{} {first}, then run this again.", here.not_ours());
        return refused(&theirs, out);
    }
    if let Found::Ours(unit, _) = &found
        && let Some(its) = here.anothers(unit, socket, &inputs.paths)
    {
        return refused(&format!("{}.", here.is_anothers(unit, &its, socket)), out);
    }
    if p.word(1) == Some("remove") {
        return Ok(remove(&here, &found, shown.state, out));
    }
    let install = Install {
        here,
        found,
        shown,
        daemon,
    };
    match install.unit(p, socket, inputs) {
        Ok(unit) => install.run(unit, &inputs.paths, out),
        Err(why) => refused(&why, out),
    }
}

/// Why no Bazhen is a service on the system `os`; none for Linux, where it depends on the computer.
fn never_on(os: &str) -> Option<&'static str> {
    match os {
        "linux" => None,
        "macos" => Some(ON_A_MAC),
        _ => Some(NO_SYSTEMD),
    }
}

/// An install, before anything is changed.
struct Install<'a> {
    here: Here,
    found: Found,
    shown: Shown,
    daemon: &'a Daemon,
}

/// Who is told about lingering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asker {
    /// A person who can answer.
    Person,
    Agent,
    /// Nobody who could answer, or who isn't known.
    Unasked,
}

impl Install<'_> {
    /// The unit to write; or why there can be none, which `Nothing was changed` follows.
    fn unit(&self, p: &Parsed, socket: &Socket, inputs: &paths::Inputs) -> Result<Unit, String> {
        let homes = homes::resolve(&inputs.paths).map_err(|e| format!("{e}."))?;
        if !same_socket(&homes.socket, &socket.path) {
            return Err(
                "This runs inside a Bazhen that has another home, so the service would start the \
                 wrong one. Run it in a terminal outside Bazhen, or name the home with \
                 BAZHEN_HOME."
                    .to_owned(),
            );
        }
        let program = program().map_err(|e| format!("bazhen can't find itself: {e}."))?;
        let program = lasting(&program);
        let program = program
            .to_str()
            .ok_or_else(|| format!("{} isn't text a service can hold.", program.display()))?;
        // What isn't given stays as an earlier install was given it; given as empty, it goes.
        let given = |name: &str| {
            let option = match name {
                "BAZHEN_HOME" => p.value("home").map(str::to_owned),
                "BAZHEN_PORT" => p.value("port").map(str::to_owned),
                _ => None,
            };
            let kept = || self.old()?.variable(name).map(str::to_owned);
            let value = option.or_else(|| std::env::var(name).ok()).or_else(kept);
            value.filter(|value| !value.is_empty())
        };
        let env = CARRIED
            .iter()
            .filter_map(|name| Some(((*name).to_owned(), given(name)?)));
        let unit = Unit {
            program: program.to_owned(),
            env: env.collect(),
        };
        unit.text().map_err(|e| format!("{e}."))?;
        let its = self.here.places_of(&unit);
        if !its.is_some_and(|its| same_socket(&its.socket, &homes.socket)) {
            return Err(format!(
                "XDG_RUNTIME_DIR isn't set here, as after `su`, so this finds another Bazhen than \
                 the service would be. Set it first: export XDG_RUNTIME_DIR={}.",
                self.here.runtime.display()
            ));
        }
        Ok(unit)
    }

    /// The service as it was.
    fn old(&self) -> Option<&Unit> {
        match &self.found {
            Found::Ours(old, _) => Some(old),
            _ => None,
        }
    }

    /// Each setting `unit` has otherwise than the service that was there.
    fn changes(&self, unit: &Unit) -> Vec<String> {
        let Some(old) = self.old() else {
            return Vec::new();
        };
        let changes = CARRIED.iter().filter_map(|name| {
            let text = match (old.variable(name), unit.variable(name)) {
                (was, is) if was == is => return None,
                (Some(was), Some(is)) => format!("Its {name} is {is} now, and was {was}."),
                (None, Some(is)) => format!("Its {name} is {is} now, and had no value."),
                (was, None) => format!(
                    "Its {name} has no value now, and was {}.",
                    was.unwrap_or_default()
                ),
            };
            Some(printable(&text))
        });
        changes.collect()
    }

    fn run(self, unit: Unit, inputs: &homes::Inputs, out: &mut Out) -> Result<Exit, Failed> {
        let Some(program) = daemon_path("bazhen service install", out) else {
            return Ok(Exit::Failed);
        };
        let runs = self.daemon.answers()?;
        if !runs {
            let socket = self.daemon.socket();
            let busy = match presence(Path::new(&socket)) {
                Presence::Absent => None,
                Presence::Unbound { lock } => Some(unbound_text(&lock)),
                Presence::Unanswering(why) => Some(unanswering_text(Path::new(&socket), &why)),
            };
            if let Some(busy) = busy {
                out.err(&format!("{busy}\n{UNCHANGED}"));
                return Ok(Exit::Failed);
            }
        }
        let is_it = self.shown.state == State::Running && self.old() == Some(&unit);
        let restarts = runs && !is_it;
        if !starts_with(&program, &unit, out) {
            return Ok(Exit::Failed);
        }
        // Asked of the Bazhen that runs now: the next one knows none of its terminals at first.
        let asker = self.asker(runs);
        if let Err(why) = self.put(&unit) {
            out.err(&why);
            return Ok(Exit::Failed);
        }
        out.line("Bazhen now starts with this computer, as a service of your account.");
        for change in self.changes(&unit) {
            out.line(&change);
        }
        let service = Service {
            paths: self.here.places_of(&unit).ok_or(Failed::NotRunning)?,
            here: self.here,
            unit,
            form: FORM,
        };
        if (restarts || !runs) && !service.takes_over(self.daemon, runs, inputs, out)? {
            return Ok(Exit::Failed);
        }
        linger(&service.here, asker, out);
        Ok(Exit::Done)
    }

    /// Who runs this: an agent where its environment or the Bazhen that runs it says so.
    fn asker(&self, runs: bool) -> Asker {
        if self.daemon.may_be_for_an_agent() {
            return Asker::Agent;
        }
        if runs {
            match self.daemon.get::<CallerResponse>("/v1/caller", CALL) {
                Ok(CallerResponse { agent_id: None }) => {}
                Ok(_) => return Asker::Agent,
                Err(_) => return Asker::Unasked,
            }
        }
        if io::stdin().is_terminal() && io::stdout().is_terminal() {
            Asker::Person
        } else {
            Asker::Unasked
        }
    }

    /// Writes the unit and switches it on. Where that fails, what was there before is put back.
    fn put(&self, unit: &Unit) -> Result<(), String> {
        let Here { file, systemd, .. } = &self.here;
        unit.write(file).map_err(|why| {
            format!(
                "the service couldn't be made: {}: {why}. {UNCHANGED}",
                file.display()
            )
        })?;
        let Err(why) = self.switch_on() else {
            // Systemd reads the file above in its place; it is only left over.
            let _: io::Result<()> = std::fs::remove_file(&self.here.copy);
            return Ok(());
        };
        let undone = match self.old() {
            Some(old) => old.write(file),
            None => std::fs::remove_file(file),
        };
        let undone = undone.map_err(|e| e.to_string());
        Err(
            match undone.and_then(|()| systemd.reload().map_err(|e| e.to_string())) {
                Ok(()) => format!("{why} {UNCHANGED}"),
                Err(left) => format!(
                    "{why} What was there before couldn't be put back in {}: {left}",
                    file.display()
                ),
            },
        )
    }

    /// Has systemd read the unit just written, sees that it can start it, and switches it on.
    fn switch_on(&self) -> Result<(), String> {
        let Here { file, systemd, .. } = &self.here;
        let failed = |why: Error| format!("the service couldn't be made: {why}.");
        systemd.reload().map_err(failed)?;
        let shown = systemd.show().map_err(failed)?;
        let real = |path: &Path| path.canonicalize().ok();
        if shown.file.as_deref().and_then(real) != real(file) {
            return Err(shown.file.map_or_else(
                || format!("Systemd doesn't read {}.", file.display()),
                |other| {
                    format!(
                        "Systemd reads {} in place of {}.",
                        other.display(),
                        file.display()
                    )
                },
            ));
        }
        if !shown.loaded {
            return Err(
                "Systemd can't start Bazhen by the file made for it. What is wrong with it: \
                 journalctl --user -n 20."
                    .to_owned(),
            );
        }
        systemd.enable().map_err(failed)
    }
}

impl Service {
    /// Starts Bazhen as the service, in place of the one that `runs`. Whether that came to be.
    fn takes_over(
        &self,
        daemon: &Daemon,
        runs: bool,
        inputs: &homes::Inputs,
        out: &mut Out,
    ) -> Result<bool, Failed> {
        if runs {
            let mut said = Out::keeping();
            if daemon_verbs::stop(daemon, None, inputs, &mut said)? != Exit::Done {
                for line in said.kept().unwrap_or_default() {
                    out.err(&line);
                }
                out.err(LATER);
                return Ok(false);
            }
        }
        let up = match self.bring_up(daemon) {
            Ok(up) => up,
            Err(why) => {
                out.err(&why);
                if runs {
                    out.err(
                        "Bazhen was stopped for this and isn't back. Your agents and shells run on. \
                         To bring it back without the service: `bazhen service remove`, then \
                         `bazhen start`.",
                    );
                }
                return Ok(false);
            }
        };
        if !up.is_service {
            out.err(&format!(
                "Bazhen runs, but not as the service: another start came first. {LATER}"
            ));
            return Ok(false);
        }
        if runs {
            out.line(
                "It was running, so it was restarted as that service. Your agents and shells run on.",
            );
        } else {
            let at = page(daemon).map_or_else(String::new, |page| format!(", at {page}"));
            out.line(&format!("It runs now{at}"));
        }
        if let Some(port) = up.port() {
            out.line(&port);
        }
        up.warn(out);
        Ok(true)
    }
}

/// Whether the settings are ones Bazhen starts with, by its own `program`'s check with those of
/// `unit`, before anything is written or stopped; says what is wrong with them where they aren't.
fn starts_with(program: &Path, unit: &Unit, out: &mut Out) -> bool {
    let given = |check: &mut Command| {
        for name in CARRIED {
            match unit.variable(name) {
                Some(value) => check.env(name, value),
                None => check.env_remove(name),
            };
        }
    };
    let Err(said) = settings_hold(program, given) else {
        return true;
    };
    out.err(&format!(
        "{}\nBazhen couldn't start with that. {UNCHANGED}",
        said.trim_end()
    ));
    false
}

/// What the daemon's `program` says is wrong with the settings, in the environment that `given` makes.
pub(crate) fn settings_hold(program: &Path, given: impl Fn(&mut Command)) -> Result<(), String> {
    let mut check = Command::new(program);
    check.arg("check").stdin(Stdio::null());
    given(&mut check);
    match check.output() {
        Ok(ran) if ran.status.success() => Ok(()),
        Ok(ran) => Err([ran.stdout, ran.stderr]
            .map(|said| String::from_utf8_lossy(&said).into_owned())
            .concat()),
        Err(why) => Err(why.to_string()),
    }
}

/// Says what lingering is where it is off, and asks a person whether to turn it on.
fn linger(here: &Here, asker: Asker, out: &mut Out) {
    match here.systemd.lingering(here.uid) {
        Some(true) => return,
        Some(false) => out.line(LINGERS_NOT),
        None => {
            out.line("To have it start before you log in, too: loginctl enable-linger");
            return;
        }
    }
    match asker {
        Asker::Agent => out.line(
            "Only the person can turn lingering on: ask them to run `loginctl enable-linger`.",
        ),
        Asker::Unasked => out.line("To turn it on: loginctl enable-linger"),
        Asker::Person if !out.is_yes("Turn lingering on? [Y/n] ") => {
            out.line("Left off. To turn it on later: loginctl enable-linger");
        }
        Asker::Person => match here.systemd.enable_lingering(here.uid) {
            Ok(()) => out.line("Done. To turn it off: loginctl disable-linger"),
            Err(why) => out.line(&format!(
                "It couldn't be turned on: {}\nTo turn it on: sudo loginctl enable-linger \
                 \"$USER\"",
                printable(&why)
            )),
        },
    }
}

/// Whether systemd has a Bazhen of the service's, or is about to.
fn is_up(state: State) -> bool {
    !matches!(state, State::Stopped | State::GaveUp | State::Refused)
}

fn remove(here: &Here, found: &Found, state: State, out: &mut Out) -> Exit {
    let runs = is_up(state);
    if *found == Found::Nothing && !runs {
        out.line("There is no service to remove.");
        return Exit::Done;
    }
    if let Err(why) = take_away(here, found, runs) {
        out.err(&format!("the service couldn't be removed: {why}"));
        return Exit::Failed;
    }
    out.line("Bazhen no longer starts with this computer.");
    let lingers = here.systemd.lingering(here.uid) == Some(true);
    let rest: Vec<&str> = [
        (runs, "It runs on until you stop it."),
        (
            lingers,
            "Lingering stays on; to turn it off: loginctl disable-linger",
        ),
    ]
    .into_iter()
    .filter_map(|(is_so, text)| is_so.then_some(text))
    .collect();
    if !rest.is_empty() {
        out.line(&rest.join(" "));
    }
    Exit::Done
}

/// Takes the unit away. Without a file systemd falls back on its own way to end a service, which
/// ends all it ever started: so one that `runs` keeps a copy until the computer restarts, also where
/// its file was gone already, and the file is put back where systemd doesn't read that copy.
fn take_away(here: &Here, found: &Found, runs: bool) -> Result<(), String> {
    let Here {
        file,
        copy,
        systemd,
        ..
    } = here;
    let at = |path: &Path, why: io::Error| format!("{}: {why}", path.display());
    let had_file = *found != Found::Nothing;
    if runs && (had_file || !copy.exists()) {
        unit::copy(file, copy).map_err(|why| at(copy, why))?;
    }
    if had_file {
        systemd.disable().map_err(|why| why.to_string())?;
        std::fs::remove_file(file).map_err(|why| at(file, why))?;
    } else {
        // Of a unit whose file is gone only a link may be left, which starts nothing.
        let _: Result<(), Error> = systemd.disable();
    }
    systemd.reload().map_err(|why| why.to_string())?;
    let real = |path: &Path| path.canonicalize().ok();
    let reads_copy = || {
        let shown = systemd.show().ok();
        shown.and_then(|shown| real(&shown.file?)) == real(copy)
    };
    if !runs || reads_copy() {
        return Ok(());
    }
    let mut why = format!(
        "systemd doesn't read {}, and without it a stop would end your shells and agents too.",
        copy.display()
    );
    if had_file {
        unit::copy(copy, file).map_err(|e| at(file, e))?;
        let again = systemd.reload().and_then(|()| systemd.enable());
        again.map_err(|e| e.to_string())?;
        why.push_str(" The service is as it was.");
    }
    Err(why)
}

/// `bazhen service status`, for the Bazhen of `whose`, a socket and the home's inputs.
fn says(
    here: &Here,
    found: &Found,
    daemon: &Daemon,
    whose: (&Socket, &homes::Inputs),
    out: &mut Out,
) -> Exit {
    let answers = matches!(daemon.answers(), Ok(true));
    let Found::Ours(unit, _) = found else {
        out.line(&if *found == Found::Theirs {
            theirs(here)
        } else {
            NONE.to_owned()
        });
        out.line(if answers {
            "runs: yes, but not as the service"
        } else {
            "runs: no"
        });
        return Exit::Done;
    };
    let shown = here.systemd.show();
    let to_agent = daemon.may_be_for_an_agent();
    out.line(&switched(here, &shown, to_agent, ", before you log in"));
    let anothers = here.anothers(unit, whose.0, whose.1);
    out.line(&match shown {
        Ok(shown) if shown.state == State::Running => format!("runs: yes, as the service{}", {
            shown.since.map_or_else(String::new, since)
        }),
        _ if answers && anothers.is_none() => "runs: yes, but not as the service".to_owned(),
        Ok(shown) => format!("runs: {}", down(shown.state)),
        Err(_) => "runs: no".to_owned(),
    });
    let program = Path::new(&unit.program);
    out.line(&format!("starts: {}", here.short(program)));
    if let Some(paths) = anothers {
        let data = here.short(Path::new(&paths.data));
        out.line(&format!(
            "  it is another home's, which keeps its data in {data}"
        ));
    }
    if !program.exists() {
        out.line(GONE);
    }
    Exit::Done
}

/// Whether the service, whose unit is there, starts by itself. `early` is said besides of one that
/// starts before a login.
fn switched(here: &Here, shown: &Result<Shown, Error>, to_agent: bool, early: &str) -> String {
    match shown {
        Err(_) => "service: installed, but systemd can't be reached from here".to_owned(),
        Ok(shown) if !shown.enabled => "service: off. Its file is there, but it doesn't start by \
                                        itself: `bazhen service install` switches it on"
            .to_owned(),
        Ok(_) => match here.systemd.lingering(here.uid) {
            Some(true) => format!("service: on. Bazhen starts with this computer{early}"),
            Some(false) if to_agent => "service: on, but only once the person logs in. Only they \
                                        can change that: ask them to run `loginctl enable-linger`"
                .to_owned(),
            Some(false) => "service: on, but only once you log in. To start it before: `loginctl \
                            enable-linger`"
                .to_owned(),
            None => "service: on. Bazhen starts with this computer".to_owned(),
        },
    }
}

fn theirs(here: &Here) -> String {
    format!("service: none of Bazhen's. {}", here.not_ours())
}

/// What `bazhen doctor` says of the service for the Bazhen on `socket`, which `answers` or doesn't.
/// Nothing where the environment names no folder with a systemd that runs services for this user:
/// there can be none then.
pub(crate) fn doctor_lines(
    socket: &Socket,
    inputs: &homes::Inputs,
    daemon: &Daemon,
    answers: bool,
) -> Vec<String> {
    let here = Here::of(inputs, std::env::vars_os().collect());
    let named = given("XDG_RUNTIME_DIR").is_some_and(|folder| Path::new(&folder).is_absolute());
    let has_manager = |here: &Here| named && here.runtime.join(MANAGER).exists();
    let Some(here) = here.filter(has_manager) else {
        return Vec::new();
    };
    let unit = match unit::found(&here.file) {
        Ok(Found::Ours(unit, _)) => unit,
        Ok(Found::Theirs) => return vec![theirs(&here)],
        Ok(Found::Nothing) => {
            let pid = answering(&socket.path).filter(|_| answers);
            let remote = pid.is_some_and(|pid| here.systemd.is_of_remote_login(pid));
            return vec![if remote { NONE_OVER_SSH } else { NONE }.to_owned()];
        }
        Err(why) => {
            let file = here.short(&here.file);
            return vec![format!("service: {file} can't be read: {why}")];
        }
    };
    if let Some(its) = here.anothers(&unit, socket, inputs) {
        let data = here.short(Path::new(&its.data));
        return vec![format!(
            "service: none for this Bazhen. The one here starts another, which keeps its data in {data}"
        )];
    }
    let shown = here.systemd.show();
    let mut lines = vec![switched(&here, &shown, daemon.may_be_for_an_agent(), "")];
    if let Ok(state @ (State::GaveUp | State::Refused)) = shown.map(|shown| shown.state) {
        lines.push(format!("  runs: {}", down(state)));
    }
    if !Path::new(&unit.program).exists() {
        lines.push(format!("  {GONE}"));
    }
    lines
}

/// Since when, with the day where that isn't today.
fn since((day, time): (String, String)) -> String {
    if day == jiff::Zoned::now().date().to_string() {
        return format!(", since {time}");
    }
    format!(", since {day} {time}")
}

/// Why a service that doesn't run doesn't.
fn down(state: State) -> &'static str {
    match state {
        State::Running | State::Starting => "it is starting",
        State::Stopping => "it is stopping",
        State::Restarting => "no. It crashed, and is about to start again",
        State::Stopped => "no",
        State::GaveUp => {
            "no. It crashed four times in a minute, so it stays down. To try again: bazhen start"
        }
        State::Refused => "no. It refused to start; `bazhen start` says why",
    }
}

/// What the unit runs, and nobody else: becomes the daemon.
pub(crate) fn hand_over(inputs: &paths::Inputs, out: &mut Out) -> Exit {
    let Some(program) = daemon_path("bazhen service run", out) else {
        return Exit::Failed;
    };
    let why = match homes::resolve(&inputs.paths) {
        Ok(paths) => become_daemon(&program, &paths).to_string(),
        Err(relative) => relative.to_string(),
    };
    out.err(&format!("bazhen can't start the daemon: {why}"));
    Exit::Failed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_of_a_mac_that_it_cant_yet_and_of_linux_nothing_before_it_has_looked() {
        assert_eq!(
            ["macos", "linux", "freebsd"].map(never_on),
            [Some(ON_A_MAC), None, Some(NO_SYSTEMD)]
        );
    }
}
