//! The verbs on the daemon itself: start it, stop it, say how it is, refresh the environment it
//! gives agents, and pair and list the browsers that may reach it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use bazhen_client::Caller;
use bazhen_client::layout::{Layout, Reader, program};
use bazhen_client::paths::{Inputs, LOCK_WAIT};
use bazhen_protocol::agents::StateSnapshot;
use bazhen_protocol::approver::{SwitchApproverRequest, SwitchApproverResponse};
use bazhen_protocol::daemon::{
    ApplyConfigResponse, DoctorResponse, EnvRefreshRequest, EnvRefreshResponse, HealthResponse,
    StopResponse,
};
use bazhen_protocol::notices::{
    DeviceKind, DevicesResponse, PairingCodeResponse, RevokeDeviceResponse,
};
use bazhen_protocol::record::Record;

use crate::absent::{Presence, presence, unanswering_text, unbound_text};
use crate::app_env::{runs_apart, without_the_apps};
use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::fmt::{encode_uri_component, local, printable};
use crate::out::Out;
use crate::paths::Socket;
use crate::service::{self, Service, Way};
use crate::{Exit, doctor, update};

/// How long a stopped daemon may take to stop answering.
const STOPPED_WITHIN: Duration = Duration::from_secs(5);
/// How long the daemon may take to take a stop, or a new environment, before it is wedged.
const SLOW_CALL: Duration = Duration::from_secs(30);

/// The daemon's binary, built beside this one.
pub(crate) const DAEMON_BIN: &str = "bazhen-daemon";
/// The option the desktop app starts Bazhen with.
const LOGIN_ENV: &str = "login-env";

/// Runs the daemon's own start-up, which detaches it and reports whether it came up: the
/// `bazhen-daemon` beside this binary, which finds its holder, hook and web build from where it is.
/// For the desktop app, which has no terminal's environment, the daemon's program is run without what
/// the app and its package added to its own and without the files the app has open, and looks for the
/// home as a terminal would. Where this Bazhen is installed as a service, systemd starts it.
pub(crate) fn start(
    p: &Parsed,
    usage: &str,
    daemon: &Daemon,
    inputs: &Inputs,
    out: &mut Out,
) -> Exit {
    if !p.has(LOGIN_ENV) {
        if let Some(said) = update::not_in_use() {
            out.err(&said);
        }
        let exit = start_here(p, daemon, inputs, out);
        if exit.code() != 0
            && let Some(said) = update::to_finish(daemon, inputs)
        {
            out.err(&said);
        }
        return exit;
    }
    if let Some(named) = ["home", "port"].into_iter().find(|&name| p.has(name)) {
        out.err(&format!(
            "start takes no --{named} with --{LOGIN_ENV}, which finds both itself\n{usage}"
        ));
        return Exit::Usage;
    }
    let command = "bazhen start --login-env";
    let Some(mut own) = daemon_program(command, out) else {
        return Exit::Failed;
    };
    let env = without_the_apps(std::env::vars_os().collect());
    own.args(["start", "--login-env"])
        .env_clear()
        .envs(env.clone());
    // Electron leaves its files open to its children: its connection to the screen, its caches and
    // their locks. The daemon would hold them for as long as it runs.
    bazhen_pid::keeps_only_its_own(&mut own);
    // The app's profile is for the app alone. The start goes on where it can't be left, and the
    // daemon says so in its log: what is said here, the app shows.
    #[cfg(target_os = "linux")]
    let _: std::io::Result<()> = bazhen_pid::next_leaves_lax_profile();
    match service::way(daemon, inputs, env, None, true) {
        Way::Through(service) => service.start_for_app(daemon, &mut own, out),
        Way::ByHand(_) => exits_as(&mut own, command, out),
    }
}

/// The start with this terminal's environment.
fn start_here(p: &Parsed, daemon: &Daemon, inputs: &Inputs, out: &mut Out) -> Exit {
    let port = p.value("port").map(str::to_owned);
    let port = port.or_else(|| std::env::var("BAZHEN_PORT").ok());
    let env = std::env::vars_os().collect();
    let said = match service::way(daemon, inputs, env, port.as_deref(), false) {
        Way::Through(service) => return service.start(daemon, out),
        Way::ByHand(said) => said,
    };
    let exit = run_daemon("start", "bazhen start", p, out);
    match said {
        Some(said) if exit.code() == 0 => out.line(&said),
        Some(said) => out.err(&said),
        None => {}
    }
    exit
}

/// Has the daemon's program ask the login shell which `bazhen` it would run, for the desktop app. It
/// runs none.
pub(crate) fn find(p: &Parsed, usage: &str, out: &mut Out) -> Exit {
    let given: Vec<_> = p.given().collect();
    if given != [LOGIN_ENV] {
        out.err(&format!("find takes --{LOGIN_ENV}, and no more\n{usage}"));
        return Exit::Usage;
    }
    let command = "bazhen find --login-env";
    let Some(mut daemon) = daemon_program(command, out) else {
        return Exit::Failed;
    };
    daemon.args(["find", "--login-env"]);
    runs_apart(&mut daemon);
    exits_as(&mut daemon, command, out)
}

/// Has the daemon's program say what is wrong with the config file, so a daemon the file keeps from
/// starting needn't run.
pub(crate) fn config_check(p: &Parsed, out: &mut Out) -> Exit {
    run_daemon("check", "bazhen config check", p, out)
}

/// Has the daemon's program, which reads what a links script prints, say what it can't use of the
/// lines on stdin.
pub(crate) fn links(p: &Parsed, usage: &str, out: &mut Out) -> Exit {
    if p.word(2) == Some("check") {
        return run_daemon("check-links", "bazhen tasks links check", p, out);
    }
    out.err(&format!("tasks links needs check\n{usage}"));
    Exit::Usage
}

/// Has the running daemon take the config file as it is now, and says what became of it.
pub(crate) fn config_apply(daemon: &Daemon, out: &mut Out) -> Result<Exit, Failed> {
    let answer: ApplyConfigResponse = daemon.post_empty("/v1/config/apply", SLOW_CALL)?;
    if !answer.mistakes.is_empty() {
        for mistake in &answer.mistakes {
            out.line(mistake);
        }
        out.err("nothing changed: put that right, then run it again");
        return Ok(Exit::Failed);
    }
    if answer.applied.is_empty() && answer.after_restart.is_empty() {
        out.line("nothing to change: Bazhen runs with config.toml as it is");
    }
    if !answer.applied.is_empty() {
        out.line(&format!("counts now: {}", answer.applied.join(", ")));
    }
    if !answer.after_restart.is_empty() {
        let names = answer.after_restart.join(", ");
        out.line(&format!("counts after `bazhen restart`: {names}"));
    }
    let any = |names: &[String], table: &str| names.iter().any(|name| name.starts_with(table));
    if any(&answer.applied, "launchers.") {
        out.line("a launcher that changed starts nothing until you start it yourself");
    }
    if any(&answer.after_restart, "launchers.") {
        out.line(
            "until that restart, such a launcher runs its old command, or nothing if it is new or \
             its tool changed",
        );
    }
    Ok(Exit::Done)
}

/// Runs the daemon's program with `verb` for `command`, and exits as it does.
fn run_daemon(verb: &str, command: &str, p: &Parsed, out: &mut Out) -> Exit {
    let Some(mut daemon) = daemon_program(command, out) else {
        return Exit::Failed;
    };
    daemon.arg(verb);
    if let Some(home) = p.value("home") {
        daemon.env("BAZHEN_HOME", home);
    }
    if let Some(port) = p.value("port") {
        daemon.env("BAZHEN_PORT", port);
    }
    exits_as(&mut daemon, command, out)
}

/// The daemon's program, for `command` to run; none, and said, where it isn't built.
fn daemon_program(command: &str, out: &mut Out) -> Option<Command> {
    daemon_path(command, out).map(Command::new)
}

/// Where that program is.
pub(crate) fn daemon_path(command: &str, out: &mut Out) -> Option<PathBuf> {
    let layout = match program() {
        Ok(program) => Layout::of(&program),
        Err(err) => {
            out.err(&format!("bazhen can't find itself: {err}"));
            return None;
        }
    };
    let bin = layout.beside(DAEMON_BIN);
    if bin.is_file() {
        return Some(bin);
    }
    let reader = Reader::of(&Caller::from_env());
    out.err(&layout.broken_without(&bin, reader).map_or_else(
        || {
            format!(
                "{command} runs the {DAEMON_BIN} built beside it, and finds none: `make build-daemon` builds it"
            )
        },
        |broken| format!("{command} needs its daemon: {broken}"),
    ));
    None
}

/// The daemon's binary as [`daemon_path`] gives it, where its holder is there too, without which it
/// refuses to start; else says so.
pub(crate) fn whole_daemon_path(command: &str, out: &mut Out) -> Option<PathBuf> {
    let bin = daemon_path(command, out)?;
    let layout = Layout::of(&bin);
    let holder = layout.holder();
    if holder.is_file() {
        return Some(bin);
    }
    let reader = Reader::of(&Caller::from_env());
    let broken = layout
        .broken_without(&holder, reader)
        .unwrap_or_else(|| format!("{} isn't there: `make build` builds it", holder.display()));
    out.err(&format!("{command} needs its holder: {broken}"));
    None
}

/// Runs `daemon` for `command`, and exits as it does.
fn exits_as(daemon: &mut Command, command: &str, out: &mut Out) -> Exit {
    match daemon.status() {
        Ok(status) => status
            .code()
            .and_then(|c| u8::try_from(c).ok())
            .map_or(Exit::Failed, Exit::Code),
        Err(e) => {
            out.err(&format!("can't run {DAEMON_BIN} for {command}: {e}"));
            Exit::Failed
        }
    }
}

/// Idempotent: a daemon that isn't running is already stopped. One that holds the start-up lock
/// with no socket is stopping or still starting, so `stop` waits, for as long as a stopping daemon
/// drains and a little more, until the lock frees, or the socket answers and it can be told to stop.
/// Once told, it is stopped when it no longer answers and has let go of the lock, whether or not
/// it acknowledged the stop. One that crashed and that its `service` is about to start again is
/// waited for too, else it would be back a second after it was said not to run. One whose stop would
/// end agents and shells too is left alone.
pub(crate) fn stop(
    daemon: &Daemon,
    service: Option<&Service>,
    inputs: &Inputs,
    out: &mut Out,
) -> Result<Exit, Failed> {
    match tell_to_stop(daemon, service, inputs, out)? {
        Told::Not(exit) => Ok(exit),
        Told::ToStop => stopped(daemon, out),
    }
}

/// What became of telling a daemon to stop.
pub(crate) enum Told {
    /// It took the stop, or the connection dropped as it was told.
    ToStop,
    /// None was told, as was said: none runs any more, or it was left alone.
    Not(Exit),
}

/// The first half of [`stop`]. An error is of before the stop was taken.
pub(crate) fn tell_to_stop(
    daemon: &Daemon,
    service: Option<&Service>,
    inputs: &Inputs,
    out: &mut Out,
) -> Result<Told, Failed> {
    let socket = daemon.socket();
    let begun = Instant::now();
    let mut waited = false;
    let mut doubted = false;
    let mut awaited = false;
    while !daemon.answers()? {
        match presence(Path::new(&socket)) {
            Presence::Absent if service.is_some_and(Service::comes_back) => {
                if Service::overdue(begun) {
                    out.err(&format!(
                        "{} Try again once it answers.",
                        Service::waited_in_vain()
                    ));
                    return Ok(Told::Not(Exit::Failed));
                }
                sleep(Duration::from_millis(100));
            }
            Presence::Absent => {
                out.line(if waited {
                    "bazhen stopped; agents keep running"
                } else {
                    "bazhen is not running"
                });
                return Ok(Told::Not(Exit::Done));
            }
            Presence::Unbound { lock } => {
                if begun.elapsed() >= LOCK_WAIT {
                    out.err(&unbound_text(&lock));
                    return Ok(Told::Not(Exit::Failed));
                }
                waited = true;
                sleep(Duration::from_millis(100));
            }
            // The service's, starting again, holds the lock while the socket of the one that crashed
            // is still there.
            seen @ Presence::Unanswering(_)
                if !seen.listens()
                    && !Service::overdue(begun)
                    && service.is_some_and(Service::comes_back) =>
            {
                awaited = true;
                sleep(Duration::from_millis(100));
            }
            // A daemon that bound its socket between the health call and the look has not been
            // given time to answer: only one that stays silent is stuck.
            Presence::Unanswering(_) if !doubted => {
                doubted = true;
                sleep(Duration::from_millis(100));
                continue;
            }
            Presence::Unanswering(why) => {
                if awaited && Service::overdue(begun) {
                    out.err(&Service::waited_in_vain());
                }
                out.err(&unanswering_text(Path::new(&socket), &why));
                return Ok(Told::Not(Exit::Failed));
            }
        }
        doubted = false;
    }
    if let Some(why) = service::takes_shells_along(&socket, inputs) {
        out.err(why);
        return Ok(Told::Not(Exit::Failed));
    }
    let _: Option<StopResponse> = daemon.post_empty_or_dropped("/v1/daemon/stop", SLOW_CALL)?;
    Ok(Told::ToStop)
}

/// The second half of [`stop`]: waits for the daemon that took it, and says how that went.
fn stopped(daemon: &Daemon, out: &mut Out) -> Result<Exit, Failed> {
    let socket = daemon.socket();
    let begun = Instant::now();
    while begun.elapsed() < STOPPED_WITHIN {
        if !daemon.answers()? {
            // A daemon stops answering as its drain begins, and is stopped when it lets go of the lock.
            match wait_for_lock(Path::new(&socket), LOCK_WAIT, |within| {
                daemon.answers_within(within)
            }) {
                Waited::Freed => out.line("bazhen stopped; agents keep running"),
                Waited::Replaced => {
                    out.line("bazhen stopped; agents keep running");
                    out.line(&format!("another daemon now answers on {socket}"));
                }
                Waited::Held(message) => {
                    out.err(&message);
                    return Ok(Exit::Failed);
                }
            }
            return Ok(Exit::Done);
        }
        sleep(Duration::from_millis(100));
    }
    out.err("bazhen is still answering after 5 s");
    Ok(Exit::Failed)
}

/// How a wait for a daemon that took a stop ended.
#[derive(Debug, PartialEq, Eq)]
enum Waited {
    /// It let go of its lock.
    Freed,
    /// Another daemon answers on the socket, so the one that took the stop is gone: a daemon that
    /// stopped answering takes no new connection (the Rust one may yet accept one already queued
    /// when it took the stop, so always an older one than the look's), and a new one binds only
    /// once it has the lock.
    Replaced,
    /// It still hadn't finished stopping when the wait ran out, as this says.
    Held(String),
}

/// Waits, for at most `limit`, for a daemon that took a stop to let go of its lock. Until it does it
/// is still stopping, whatever its socket shows: the socket goes as its drain begins, and until then
/// a look may find it too busy to take a connection, or take one nobody accepts. A socket that takes
/// a connection is asked, by `answers` within what is left of `limit`, whether a daemon there
/// answers; one that answers with an error isn't taken for one.
fn wait_for_lock(
    socket: &Path,
    limit: Duration,
    mut answers: impl FnMut(Duration) -> Result<bool, Failed>,
) -> Waited {
    let begun = Instant::now();
    loop {
        let seen = presence(socket);
        let left = limit.saturating_sub(begun.elapsed());
        if seen.listens() && !left.is_zero() && answers(left).unwrap_or(false) {
            return Waited::Replaced;
        }
        let still = match seen {
            Presence::Absent => return Waited::Freed,
            Presence::Unbound { lock } => format!(
                "a daemon still holds {} and has no socket; try again in a moment",
                lock.display()
            ),
            Presence::Unanswering(why) => format!(
                "it doesn't answer on {} and may be stuck or busy ({why})",
                socket.display()
            ),
        };
        if begun.elapsed() >= limit {
            return Waited::Held(format!(
                "bazhen took the stop but hasn't finished stopping: {still}"
            ));
        }
        sleep(Duration::from_millis(100));
    }
}

/// How the daemon is, and its agents by state. Fails when its store can't be opened, which it
/// says instead of the agents: they are read from the store.
/// `version` is this program's own.
pub(crate) fn status(
    daemon: &Daemon,
    version: &str,
    inputs: &Inputs,
    out: &mut Out,
) -> Result<Exit, Failed> {
    let health: HealthResponse = match daemon.get("/v1/health", CALL) {
        Err(Failed::NotRunning)
            if presence(Path::new(&daemon.socket())) == Presence::Absent
                && let Some(said) = update::to_finish(daemon, inputs) =>
        {
            out.err(&format!("bazhen is not running. {said}"));
            return Ok(Exit::NotRunning);
        }
        health => health?,
    };
    if let Some(store) = &health.store {
        for line in doctor::build_lines(&health.app_version, &health.protocol_id, ", running") {
            out.line(&line);
        }
        out.line(&doctor::store_line(store));
        for r in &health.runtimes {
            out.line(&doctor::runtime_line(r));
        }
        return Ok(Exit::Failed);
    }
    let state: StateSnapshot = daemon.get("/v1/state", CALL)?;
    let mut by_state: Vec<(&str, usize)> = Vec::new();
    for agent in &state.agents {
        let s = agent.state.as_str();
        match by_state.iter_mut().find(|(k, _)| *k == s) {
            Some(group) => group.1 += 1,
            None => by_state.push((s, 1)),
        }
    }
    let agents: Vec<String> = by_state.iter().map(|(s, n)| format!("{n} {s}")).collect();
    let agents = if agents.is_empty() {
        "none".to_owned()
    } else {
        agents.join(", ")
    };
    for line in doctor::build_lines(&health.app_version, &health.protocol_id, ", running") {
        out.line(&line);
    }
    for line in update::lines(daemon, version, &health.app_version) {
        out.line(&line);
    }
    if let Some(page) = &health.page {
        out.line(&format!("page: {}", printable(page)));
    }
    for r in &health.runtimes {
        out.line(&doctor::runtime_line(r));
    }
    out.line(&format!("agents: {agents}"));
    Ok(Exit::Done)
}

/// What the daemon runs with, for diagnosing it. Fails when the daemon or its runtime can't be
/// reached, or its store can't be opened, which it says first; a missing hook binary is a warning.
pub(crate) fn doctor(
    daemon: &Daemon,
    version: &str,
    at: &Socket,
    inputs: &Inputs,
    out: &mut Out,
) -> Result<Exit, Failed> {
    if !daemon.answers()? {
        let socket = daemon.socket();
        let presence = presence(Path::new(&socket));
        let of_update = (presence == Presence::Absent).then(|| update::to_finish(daemon, inputs));
        out.line(&match presence {
            Presence::Absent => format!("daemon: not running (no answer on {socket})"),
            Presence::Unbound { lock } => format!(
                "daemon: stopping or still starting (holds {}, has no socket)",
                lock.display()
            ),
            Presence::Unanswering(why) => {
                format!("daemon: not answering on {socket}; it may be stuck or busy ({why})")
            }
        });
        let of_service = service::doctor_lines(at, inputs, daemon, false);
        for line in of_update.flatten().iter().chain(&of_service) {
            out.line(line);
        }
        return Ok(Exit::Failed);
    }
    let health: HealthResponse = daemon.get("/v1/health", CALL)?;
    if let Some(store) = &health.store {
        out.line(&doctor::store_line(store));
    }
    let d: DoctorResponse = daemon.get("/v1/daemon/doctor", CALL)?;
    let to_agent = daemon.may_be_for_an_agent();
    let of_service = service::doctor_lines(at, inputs, daemon, true);
    let lines = doctor::lines(&d, std::env::consts::OS == "macos", to_agent);
    let of_updates = update::lines(daemon, version, &d.app_version);
    for line in lines.iter().chain(&of_updates).chain(&of_service) {
        out.line(line);
    }
    Ok(
        if health.store.is_some() || doctor::any_unreachable(&d.runtimes) {
            Exit::Failed
        } else {
            Exit::Done
        },
    )
}

/// Has the daemon ask the login shell anew what agents started from now on get.
pub(crate) fn env_refresh(daemon: &Daemon, out: &mut Out) -> Result<Exit, Failed> {
    let env = std::env::vars_os()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.to_string_lossy().into_owned(),
            )
        })
        .collect();
    let request = EnvRefreshRequest {
        env: Record::new(env),
    };
    let r: EnvRefreshResponse = match daemon.post("/v1/daemon/env", &request, SLOW_CALL) {
        // Why the login shell gave no environment is for the person to read.
        Err(Failed::Rejected(rejection)) if let Some(said) = rejection.said() => {
            out.err(&said);
            return Ok(Exit::Failed);
        }
        answered => answered?,
    };
    let removed: Vec<String> = r
        .removed
        .entries()
        .iter()
        .map(|(rule, count)| format!("{rule} {count}"))
        .collect();
    let removed = if removed.is_empty() {
        "none".to_owned()
    } else {
        removed.join(", ")
    };
    out.line(&format!(
        "environment refreshed: {} variables kept; removed: {removed}",
        r.kept
    ));
    out.line(&format!(
        "  asked your login shell ({}), not this one: a variable set only here isn't in it",
        r.shell
    ));
    if !r.refused.is_empty() {
        out.line(&format!(
            "  left as they were (no process's environment can carry them): {}",
            r.refused.join(", ")
        ));
    }
    if !r.unchanged.is_empty() {
        out.line(&format!(
            "  {} running agents keep their environment until respawned:",
            r.unchanged.len()
        ));
        for id in &r.unchanged {
            out.line(&format!("    {id}"));
        }
    }
    Ok(Exit::Done)
}

/// A code for pairing a browser: shown to whoever ran this, and nowhere else.
pub(crate) fn pair(daemon: &Daemon, out: &mut Out) -> Result<Exit, Failed> {
    let r: PairingCodeResponse = daemon.post_empty("/v1/pairing/codes", CALL)?;
    let (first, second) = r
        .code
        .split_at_checked(r.code.len() / 2)
        .unwrap_or((r.code.as_str(), ""));
    out.line(&format!("pairing code: {first}-{second}"));
    // A shell may be on another computer than the browser's page, over ssh.
    let computer = crate::remote::computer(daemon);
    out.line(&format!(
        "it is for the Bazhen on {}, and for no other computer's",
        printable(&computer)
    ));
    out.line(&format!(
        "enter it in the browser to pair; it works once, until {}",
        local(&r.expires_at, "%H:%M:%S")
    ));
    for origin in &r.origins {
        out.line(&format!("  open {origin}"));
    }
    Ok(Exit::Done)
}

pub(crate) fn approver_off(daemon: &Daemon, out: &mut Out) -> Result<Exit, Failed> {
    let request = SwitchApproverRequest { on: false };
    let _: SwitchApproverResponse = daemon.post("/v1/approver", &request, CALL)?;
    out.line("the automatic approver is off; permission requests come to you");
    Ok(Exit::Done)
}

pub(crate) fn devices(
    p: &Parsed,
    daemon: &Daemon,
    now_ms: i64,
    out: &mut Out,
) -> Result<Exit, Failed> {
    if p.word(1) == Some("revoke") {
        let Some(id) = p.word(2) else {
            out.err("usage: bazhen devices revoke <id>");
            return Ok(Exit::Usage);
        };
        let _: RevokeDeviceResponse = daemon.post_empty(
            &format!("/v1/devices/{}/revoke", encode_uri_component(id)),
            CALL,
        )?;
        out.line(&format!("revoked {id}; its open views are closed"));
        return Ok(Exit::Done);
    }
    let r: DevicesResponse = daemon.get("/v1/devices", CALL)?;
    if r.devices.is_empty() {
        out.line("no paired devices; pair one with `bazhen devices pair`");
    }
    for d in &r.devices {
        let expires = d.expires_at.as_deref();
        let expires = expires.and_then(bazhen_protocol::time::timestamp_ms);
        let lapsed = if expires.is_some_and(|ms| ms <= now_ms) {
            " (expired)"
        } else {
            ""
        };
        let from = d.origin.as_deref().map(printable);
        let from = from.map_or_else(String::new, |origin| format!(" from {origin}"));
        let what = match d.kind {
            DeviceKind::Browser => "",
            DeviceKind::Computer => " (desktop app on another computer)",
        };
        out.line(&format!(
            "{}  {}{what}  paired {}{from}, last used {}{lapsed}",
            d.id,
            printable(&d.name),
            d.paired_at,
            d.last_seen_at
        ));
    }
    Ok(Exit::Done)
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::thread;

    use bazhen_client::paths::lock_of;

    use super::*;
    use crate::testing::{Dir, hold};

    /// A wait that runs out in a test's time.
    const SHORT: Duration = Duration::from_millis(300);

    /// A socket file nothing listens on: it refuses connections.
    fn refusing(dir: &Dir) -> PathBuf {
        let socket = dir.socket();
        drop(UnixListener::bind(&socket).unwrap());
        socket
    }

    #[test]
    fn waits_for_the_lock_to_free_though_the_socket_still_refuses() {
        let dir = Dir::new("wait-refusing");
        let socket = refusing(&dir);
        let daemon = hold(&socket);
        let freed = thread::spawn(move || {
            sleep(Duration::from_millis(300));
            let at = Instant::now();
            drop(daemon);
            at
        });
        let waited = wait_for_lock(&socket, LOCK_WAIT, |_| Ok(false));
        let ended = Instant::now();
        assert_eq!(waited, Waited::Freed);
        assert!(
            ended >= freed.join().unwrap(),
            "the wait ended before the lock freed"
        );
    }

    #[test]
    fn fails_as_unanswering_when_the_lock_outlasts_the_wait_behind_a_refusing_socket() {
        let dir = Dir::new("wait-refusing-out");
        let socket = refusing(&dir);
        let _daemon = hold(&socket);
        let begun = Instant::now();
        let waited = wait_for_lock(&socket, SHORT, |_| Ok(false));
        assert!(begun.elapsed() >= SHORT, "gave up before the wait ran out");
        assert_eq!(
            waited,
            Waited::Held(format!(
                "bazhen took the stop but hasn't finished stopping: it doesn't answer on {} and may \
                 be stuck or busy (a daemon holds {}, yet its socket refuses connections)",
                socket.display(),
                lock_of(&socket).display()
            ))
        );
    }

    #[test]
    fn fails_as_still_stopping_when_the_lock_outlasts_the_wait_with_no_socket() {
        let dir = Dir::new("wait-unbound-out");
        let socket = dir.socket();
        let _daemon = hold(&socket);
        let begun = Instant::now();
        let waited = wait_for_lock(&socket, SHORT, |_| Ok(false));
        assert!(begun.elapsed() >= SHORT, "gave up before the wait ran out");
        assert_eq!(
            waited,
            Waited::Held(format!(
                "bazhen took the stop but hasn't finished stopping: a daemon still holds {} and \
                 has no socket; try again in a moment",
                lock_of(&socket).display()
            ))
        );
    }

    #[test]
    fn ends_when_another_daemon_answers_on_the_socket_though_the_lock_is_held() {
        let dir = Dir::new("wait-replaced");
        let socket = dir.socket();
        let _next = UnixListener::bind(&socket).unwrap();
        let _daemon = hold(&socket);
        assert_eq!(
            wait_for_lock(&socket, LOCK_WAIT, |_| Ok(true)),
            Waited::Replaced
        );
        // Control: the same socket, with nothing answering on it, is waited on to the end.
        let waited = wait_for_lock(&socket, SHORT, |_| Ok(false));
        assert!(
            matches!(&waited, Waited::Held(m) if m.ends_with("(something listens on its socket)")),
            "{waited:?}"
        );
    }

    #[test]
    fn keeps_waiting_where_what_listens_on_the_socket_answers_with_an_error() {
        let dir = Dir::new("wait-erring");
        let socket = dir.socket();
        let _next = UnixListener::bind(&socket).unwrap();
        let _daemon = hold(&socket);
        let waited = wait_for_lock(&socket, SHORT, |_| {
            Err(Failed::Refused("not a daemon".to_owned()))
        });
        assert!(
            matches!(&waited, Waited::Held(m) if m.ends_with("(something listens on its socket)")),
            "{waited:?}"
        );
    }

    #[test]
    fn asks_within_what_is_left_of_the_wait() {
        let dir = Dir::new("wait-within");
        let socket = dir.socket();
        let _next = UnixListener::bind(&socket).unwrap();
        let _daemon = hold(&socket);
        let mut asked = Vec::new();
        wait_for_lock(&socket, SHORT, |within| {
            asked.push(within);
            Ok(false)
        });
        assert_ne!(asked, Vec::<Duration>::new(), "never asked");
        assert!(
            asked
                .iter()
                .all(|within| *within < SHORT && !within.is_zero()),
            "{asked:?}"
        );
    }

    #[test]
    fn asks_whether_a_daemon_answers_only_where_the_socket_takes_a_connection() {
        let dir = Dir::new("wait-asks");
        let socket = refusing(&dir);
        let _daemon = hold(&socket);
        let asked = std::cell::Cell::new(0);
        let answers = |_| {
            asked.set(asked.get() + 1);
            Ok(true)
        };
        let waited = wait_for_lock(&socket, SHORT, answers);
        assert!(matches!(waited, Waited::Held(_)), "{waited:?}");
        assert_eq!(asked.get(), 0);
    }
}
