//! `bazhen terminals attach <agent|shell|terminal>`: the person's own terminal on one of Bazhen's, through
//! the daemon's socket, as an interactive view like the web app's; or with `--direct`, straight to
//! a terminal's holder when the daemon is down. `Ctrl-] Ctrl-]` detaches, or the keys `--detach-keys`
//! or `config.toml` names.
//!
//! Its attachment state is public so the fuzz targets in `fuzz/` can reach it.

pub mod attachment;
pub mod direct;
mod keys;
mod link;
pub(crate) mod tty;

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bazhen_client::Caller;
use bazhen_protocol::agents::{Agent, AgentState, ExitStatus, HarnessId, StateSnapshot};
use bazhen_protocol::id::protocol_id;
use bazhen_protocol::ids::is_id;
use bazhen_protocol::waits::{AgentCondition, WaitCondition, WaitRequest, WaitResponse};
use serde::Deserialize;

use self::attachment::{Attachment, Ending};
use self::direct::Direct;
use self::keys::Detach;
use self::link::Outcome;
use crate::absent::daemon_absent;
use crate::args::Parsed;
use crate::call::{ANOTHER_BUILD, CALL, Daemon, Failed};
use crate::out::Out;
use crate::target::{Named, agent_named, named, unknown};
use crate::{Exit, TERMINALS_USAGE};

/// How long an attachment that ended on its program's exit waits for the daemon to record it.
const RECORDED_WITHIN: Duration = Duration::from_secs(2);

const NOT_A_TERMINAL: &str =
    "bazhen terminals attach takes over a terminal: run it in one, not from a pipe or a script";

/// All attaching reads of `/v1/health`, so a daemon of another build still answers it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answering {
    protocol_id: String,
}

/// How an attachment came to an end, by either path.
enum Done {
    Ended(Ending),
    /// The daemon stopped answering.
    DaemonGone,
    /// The holder hung up.
    HolderGone,
    Broke(io::Error),
}

/// Attaches to the terminal `p` names, through the daemon at `socket` or, with `--direct` or no
/// daemon to answer, straight to its holder.
pub(crate) fn run(
    p: &Parsed,
    socket: &Path,
    daemon: &Daemon,
    out: &mut Out,
) -> Result<Exit, Failed> {
    let stray: Vec<&str> = p
        .given()
        .filter(|o| !["home", "direct", "detach-keys"].contains(o))
        .collect();
    let (Some(target), None, true) = (p.word(1), p.word(2), stray.is_empty()) else {
        out.err(&format!(
            "bazhen terminals attach takes one agent, shell or terminal, and no option but --direct, \
             --detach-keys and --home\n{TERMINALS_USAGE}"
        ));
        return Ok(Exit::Usage);
    };
    let detach = match keys::detach(p.value("detach-keys"), config_dir(p).as_deref()) {
        Ok(detach) => detach,
        Err(why) => {
            out.err(&format!("bazhen terminals attach {why}\n{TERMINALS_USAGE}"));
            return Ok(Exit::Usage);
        }
    };
    let holders = bazhen_client::paths::holders_dir(
        socket.parent().unwrap_or(socket),
        rustix::process::getuid().as_raw(),
    );
    if p.has("direct") {
        return straight(&holders, socket, daemon, target, &detach, out);
    }
    match daemon.get::<Answering>("/v1/health", CALL) {
        Ok(health) if health.protocol_id != protocol_id() => {
            out.err(ANOTHER_BUILD);
            return Ok(Exit::Failed);
        }
        Ok(_) => {}
        Err(Failed::NotRunning) if is_id("term", target) => {
            if let Err(why) = daemon_absent(socket) {
                out.err(&format!(
                    "the daemon doesn't answer, but may be running ({why}), so attach won't go \
                     around it: `bazhen terminals attach --direct {target}` can view the terminal"
                ));
                return Ok(Exit::NotRunning);
            }
            out.err("bazhen is not running: attaching straight to the terminal's holder");
            return straight(&holders, socket, daemon, target, &detach, out);
        }
        Err(e) => return Err(e),
    }
    let state: StateSnapshot = daemon.get("/v1/state", CALL)?;
    let terminal = match terminal_of(&state, target) {
        Ok(terminal) => terminal,
        Err(why) => {
            out.err(&why);
            return Ok(Exit::Failed);
        }
    };
    if !tty::interactive() {
        out.err(NOT_A_TERMINAL);
        return Ok(Exit::Failed);
    }
    let caller = Caller::from_env();
    let size =
        tty::size().map_err(|e| Failed::Refused(format!("can't read the terminal's size: {e}")))?;
    let mut ws = link::open(socket, &terminal, &caller, &Attachment::hello(size))?;
    starting(target, &detach, out);
    let (resizes, stops, raw) = take_over()?;
    let mut notes = Vec::new();
    let mut rejoined = false;
    let outcome = loop {
        let mut attachment = Attachment::sized(tty::size().unwrap_or(size), detach.keys.clone());
        let outcome = link::pump(&mut ws, &mut attachment, &resizes, &stops, &mut notes);
        if !matches!(outcome, Ok(Outcome::Ended(Ending::Evicted))) || rejoined {
            break outcome;
        }
        rejoined = true;
        let size = tty::size().unwrap_or(size);
        match link::open(socket, &terminal, &caller, &Attachment::hello(size)) {
            Ok(again) => ws = again,
            Err(Failed::NotRunning) => break Ok(Outcome::Gone),
            Err(Failed::Refused(why) | Failed::Unsendable(why)) => {
                break Ok(Outcome::Ended(Ending::Failed(why)));
            }
            Err(Failed::Rejected(rejection)) => {
                break Ok(Outcome::Ended(Ending::Failed(rejection.to_string())));
            }
        }
        if let Err(e) = tty::clear() {
            break Err(e);
        }
    };
    drop(raw);
    let done = match outcome {
        Ok(Outcome::Ended(ending)) => Done::Ended(ending),
        Ok(Outcome::Gone) => Done::DaemonGone,
        Err(e) => Done::Broke(e),
    };
    let left = exited_agent(&done, daemon, target);
    let (done, after) = read_as(done, left);
    Ok(report(done, target, after.as_ref(), &notes, out))
}

/// The agent `target` names, once its program's exit ended the attachment, as the daemon has
/// recorded the exit; none for any other ending, a shell or a terminal, or no daemon to say. A
/// direct attachment hears of the exit from the holder alongside the daemon, and may be first.
fn exited_agent(done: &Done, daemon: &Daemon, target: &str) -> Option<Agent> {
    if !matches!(done, Done::Ended(Ending::ProgramExited(_))) {
        return None;
    }
    let state: StateSnapshot = daemon.get("/v1/state", CALL).ok()?;
    let agent = agent_named(&state, target)?.clone();
    if !matches!(agent.state, AgentState::Starting | AgentState::Running) {
        return Some(agent);
    }
    let request = WaitRequest {
        condition: WaitCondition::Agent {
            agent_id: agent.id.clone(),
            until: AgentCondition::Exited,
        },
        timeout_ms: u64::try_from(RECORDED_WITHIN.as_millis()).unwrap_or(u64::MAX),
        resumed: None,
    };
    match daemon.post::<WaitResponse>("/v1/waits", &request, RECORDED_WITHIN + CALL) {
        Ok(WaitResponse {
            agent: Some(after), ..
        }) => Some(after),
        _ => Some(agent),
    }
}

/// How the person should read `done`, given the agent its program's exit left: an exit a close
/// caused is the close, with nothing to start again.
fn read_as(done: Done, agent: Option<Agent>) -> (Done, Option<Agent>) {
    match agent {
        Some(a) if matches!(a.state, AgentState::Closing | AgentState::Closed) => {
            (Done::Ended(Ending::Closed), None)
        }
        agent => (done, agent),
    }
}

/// Attaches straight to `target`'s holder, in `holders`. It asks to type only when no daemon
/// answers, and says so when it can't.
fn straight(
    holders: &Path,
    socket: &Path,
    daemon: &Daemon,
    target: &str,
    detach: &Detach,
    out: &mut Out,
) -> Result<Exit, Failed> {
    if !is_id("term", target) {
        out.err("bazhen terminals attach --direct takes a terminal id: names are the daemon's to resolve");
        return Ok(Exit::Usage);
    }
    if !tty::interactive() {
        out.err(NOT_A_TERMINAL);
        return Ok(Exit::Failed);
    }
    // Only a daemon that is surely not there can't be holding the terminal's input: one that is
    // slow, or whose socket can't be read, may be, so the attachment never types behind it.
    let absent = daemon_absent(socket);
    let asks = absent.is_ok();
    let (mut stream, hello, mut decoder) = direct::open(holders, target, asks)?;
    let mut notes = Vec::new();
    if let Err(why) = absent {
        notes.push(format!(
            "a daemon may be running ({why}), so --direct only viewed the terminal: attach \
             without it to type"
        ));
    } else if !hello.writer {
        notes.push(
            "another connection holds the terminal's input, so this attachment only viewed it"
                .to_owned(),
        );
    }
    let mut direct = Direct::new(asks && hello.writer, detach.keys.clone());
    starting(target, detach, out);
    let (resizes, stops, raw) = take_over()?;
    let outcome = direct::pump(
        &mut stream,
        &mut decoder,
        &mut direct,
        direct::Watched {
            resizes: &resizes,
            stops: &stops,
            daemon: socket,
        },
        &mut notes,
    );
    drop(raw);
    let done = match outcome {
        Ok(Some(ending)) => Done::Ended(ending),
        Ok(None) => Done::HolderGone,
        Err(e) => Done::Broke(e),
    };
    let left = exited_agent(&done, daemon, target);
    let (done, after) = read_as(done, left);
    Ok(report(done, target, after.as_ref(), &notes, out))
}

/// The config directory of the home `--home`, `BAZHEN_HOME` or the XDG variables name.
fn config_dir(p: &Parsed) -> Option<PathBuf> {
    let inputs =
        bazhen_client::paths::Inputs::current(p.value("home"), rustix::process::getuid().as_raw());
    bazhen_client::paths::resolve(&inputs)
        .ok()
        .map(|paths| PathBuf::from(paths.config))
}

/// Says which keys detach, as the attachment takes over the person's terminal, on either path.
fn starting(target: &str, detach: &Detach, out: &mut Out) {
    if let Some(why) = &detach.passed_over {
        out.err(&format!("bazhen: {why}, so the default keys detach"));
    }
    out.err(&format!("attaching to {target}: {} detaches", detach.keys));
}

/// The person's terminal, raw, with its resizes and the signals to stop watched.
fn take_over() -> Result<(tty::Wakeups, tty::Stops, tty::Raw), Failed> {
    let watching = |e: io::Error| Failed::Refused(format!("can't watch for signals: {e}"));
    let resizes = tty::Wakeups::resizes().map_err(watching)?;
    let stops = tty::Stops::watch().map_err(watching)?;
    let raw = tty::Raw::enter()
        .map_err(|e| Failed::Refused(format!("can't take over the terminal: {e}")))?;
    Ok((resizes, stops, raw))
}

/// Says how the attachment to `target` ended, with what the daemon or holder said on the way,
/// once the person's terminal is theirs again. `agent` is what `target` names, once its program's
/// exit ended it.
fn report(
    done: Done,
    target: &str,
    agent: Option<&Agent>,
    notes: &[String],
    out: &mut Out,
) -> Exit {
    for note in notes {
        out.err(&format!("bazhen: {note}"));
    }
    let (said, exit) = match done {
        Done::Ended(Ending::Detached) => (format!("detached from {target}"), Exit::Done),
        Done::Ended(Ending::Yielded) => (
            format!(
                "the daemon is back, so this attachment let go of {target}'s input: \
                 `bazhen terminals attach {target}` goes on through it"
            ),
            Exit::Done,
        ),
        Done::Ended(Ending::Stopped) => (
            format!("stopped by a signal; {target} goes on"),
            Exit::Failed,
        ),
        Done::Ended(Ending::ProgramExited(status)) => {
            (program_exited(target, agent, &status), Exit::Done)
        }
        Done::Ended(Ending::Closed) => (format!("{target}: the terminal closed"), Exit::Done),
        Done::Ended(Ending::Evicted) => (
            "fell behind the terminal's output twice in a row: attach again".to_owned(),
            Exit::Failed,
        ),
        Done::Ended(Ending::Lost) => (format!("the daemon lost {target}'s terminal"), Exit::Failed),
        Done::Ended(Ending::Failed(why)) => (why, Exit::Failed),
        Done::DaemonGone => ("the daemon stopped answering".to_owned(), Exit::NotRunning),
        Done::HolderGone => (
            format!("{target}'s holder hung up: the terminal has ended"),
            Exit::Failed,
        ),
        Done::Broke(e) => (format!("the attachment broke: {e}"), Exit::Failed),
    };
    out.err(&said);
    exit
}

/// Says that `target`'s program exited, and for an agent, what's kept and what starts it again.
fn program_exited(target: &str, agent: Option<&Agent>, status: &ExitStatus) -> String {
    let how = match status {
        ExitStatus::Exited { code } => format!("code {code}"),
        ExitStatus::Signalled { signal } => format!("signal {signal}"),
        ExitStatus::Unknown => "how is unknown".to_owned(),
    };
    let Some(agent) = agent else {
        return format!("{target}: its program exited ({how})");
    };
    let name = &agent.name;
    let harness = match agent.harness {
        HarnessId::ClaudeCode => "Claude Code",
        HarnessId::Codex => "Codex",
    };
    let close = format!("`bazhen agents close {name}` ends it");
    if agent.resumable {
        format!(
            "{name}: {harness} exited ({how}); its terminal and thread are kept. `bazhen agents \
             respawn {name}` starts it again on the same thread; {close}."
        )
    } else {
        format!(
            "{name}: {harness} exited ({how}); its terminal is kept, but no thread to resume. \
             `bazhen agents relaunch {name} --fresh` starts it on a new one; {close}."
        )
    }
}

/// The terminal `target` names, refused, saying why, when there's none or it can't be attached to.
fn terminal_of(state: &StateSnapshot, target: &str) -> Result<String, String> {
    match named(state, target) {
        None => Err(unknown(target)),
        Some(Named {
            terminal: Some(terminal),
            attachable: true,
            ..
        }) => Ok(terminal),
        Some(Named { unserved: true, .. }) => Err(format!(
            "{target} runs on a holder this build can't speak to: restart it, then attach"
        )),
        Some(_) => Err(format!("{target} has no running terminal to attach to")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The protocol's example agent, as a Codex agent named `name` whose thread may resume.
    fn codex(name: &str, resumable: bool) -> Agent {
        let examples: serde_json::Value = bazhen_protocol::wire::from_slice(include_bytes!(
            "../../../packages/protocol/fixtures/api/StateSnapshot.json"
        ))
        .unwrap();
        let state: StateSnapshot = serde_json::from_value(examples[0]["wire"].clone()).unwrap();
        let mut agent = state.agents[0].clone();
        agent.name = name.to_owned();
        agent.harness = HarnessId::Codex;
        agent.resumable = resumable;
        agent
    }

    #[test]
    fn says_what_an_agents_exit_keeps_and_what_starts_it_again() {
        let resumes = codex("scout", true);
        let fresh = codex("scout", false);
        let code = |code| ExitStatus::Exited { code };
        assert_eq!(
            [
                program_exited("term_x", Some(&resumes), &code(0)),
                program_exited("scout", Some(&fresh), &code(1)),
            ],
            [
                "scout: Codex exited (code 0); its terminal and thread are kept. `bazhen agents \
                 respawn scout` starts it again on the same thread; `bazhen agents close scout` \
                 ends it.",
                "scout: Codex exited (code 1); its terminal is kept, but no thread to resume. \
                 `bazhen agents relaunch scout --fresh` starts it on a new one; `bazhen agents \
                 close scout` ends it.",
            ]
        );
    }

    #[test]
    fn reads_an_exit_a_close_caused_as_the_close() {
        let exited = || Done::Ended(Ending::ProgramExited(ExitStatus::Exited { code: 0 }));
        let at = |state| {
            let mut agent = codex("scout", true);
            agent.state = state;
            read_as(exited(), Some(agent))
        };
        let read = [
            at(AgentState::Closing),
            at(AgentState::Closed),
            at(AgentState::Exited),
            read_as(exited(), None),
        ]
        .map(|(done, agent)| (matches!(done, Done::Ended(Ending::Closed)), agent.is_some()));
        assert_eq!(
            read,
            [(true, false), (true, false), (false, true), (false, false)]
        );
    }

    #[test]
    fn says_only_that_a_shells_or_terminals_program_exited() {
        let signalled = ExitStatus::Signalled {
            signal: "SIGHUP".to_owned(),
        };
        assert_eq!(
            [
                program_exited("build", None, &ExitStatus::Exited { code: 2 }),
                program_exited("term_x", None, &signalled),
                program_exited("term_x", None, &ExitStatus::Unknown),
            ],
            [
                "build: its program exited (code 2)",
                "term_x: its program exited (signal SIGHUP)",
                "term_x: its program exited (how is unknown)",
            ]
        );
    }
}
