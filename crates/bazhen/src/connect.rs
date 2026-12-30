//! `agents connect`: opens the way to a launcher's own computer, which may start it, and waits. Only a
//! person does that; the daemon refuses an agent.

use std::thread::sleep;
use std::time::Duration;

use bazhen_protocol::agents::{
    ConnectLauncherRequest, ConnectState, LauncherConnection, ListedLauncher,
};

use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::fmt::printable;
use crate::lifecycle::{by_person, pretty, show_first_of, started_on};
use crate::out::Out;
use crate::tasks::{Step, Stop, need, usage};

/// How often it is asked how far the way is.
const EVERY: Duration = Duration::from_secs(1);

/// How many seconds lie between two words on how long it has taken.
const TOLD: u64 = 30;

/// Opens the way to the computer of the launcher `p` names, and waits until it is open.
pub(crate) fn connect(p: &Parsed, daemon: &Daemon, out: &mut Out) -> Step<String> {
    let given = need(p.word(1), "the launcher")?;
    let (_, launcher) = started_on(given, daemon)?;
    let Some(launcher) = launcher.filter(|launcher| launcher.remote) else {
        return usage(format!(
            "agents connect takes a launcher whose sessions are on another computer, not {}",
            printable(given)
        ));
    };
    let name = &launcher.name;
    let (Some(command), Some(digest)) = (&launcher.connect, launcher.digest.clone()) else {
        return Err(Stop::Refused(format!(
            "config.toml gives the launcher {name} no connect, the command that would open the way \
             to its computer"
        )));
    };
    if !by_person(daemon)? {
        return Err(Stop::Refused(format!(
            "connecting {name} may start its computer, so a person does that: ask them to press \
             Connect where they start an agent through {name}, or to run bazhen agents connect {name}"
        )));
    }
    show_first_of(&launcher, command, "", out);
    let path = format!("/v1/launchers/{name}/connect");
    let mut now: LauncherConnection =
        daemon.post(&path, &ConnectLauncherRequest { digest }, CALL)?;
    if now.state == ConnectState::Connecting {
        out.err(&format!(
            "Connecting to {name}, which can take minutes. Ctrl-C stops waiting, not connecting."
        ));
    }
    let mut told = 0;
    while now.state == ConnectState::Connecting {
        let seconds = now.for_seconds.unwrap_or_default();
        if seconds / TOLD > told {
            told = seconds / TOLD;
            out.err(&format!("Still connecting, for {}.", now.lasting()));
        }
        sleep(EVERY);
        now = daemon.get(&path, CALL)?;
    }
    match now.state {
        ConnectState::Connected if p.has("json") => pretty(&now),
        ConnectState::Connected => Ok(format!("{name} is connected")),
        ConnectState::Failed => {
            let why = now.why.as_deref().map_or_else(String::new, printable);
            Err(Stop::Refused(format!("{name} isn't connected. {why}")))
        }
        ConnectState::None | ConnectState::Connecting => Err(Stop::Refused(format!(
            "Bazhen no longer knows of it: its launcher changed or Bazhen was restarted. Connect \
             {name} again"
        ))),
    }
}

/// Why a call through `launcher` came to nothing. Where its computer isn't connected, a person is
/// told how to connect it; the daemon's words tell an agent whom to ask.
pub(crate) fn or_connect(failed: Failed, launcher: &ListedLauncher, to_person: bool) -> Stop {
    match &failed {
        Failed::Rejected(rejection) if rejection.not_connected() => {
            let Some(said) = rejection.said() else {
                return failed.into();
            };
            let name = &launcher.name;
            let how = format!(". bazhen agents connect {name} connects it, and waits until it is");
            Stop::Refused(said + if to_person { &how } else { "" })
        }
        _ => failed.into(),
    }
}
