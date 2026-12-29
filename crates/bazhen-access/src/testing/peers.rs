//! What a test says of a caller's process, in place of reading one.

use std::collections::HashMap;
use std::os::fd::BorrowedFd;

use bazhen_peer::{Peer, Refused};
use bazhen_protocol::ids::AgentId;

use crate::peer::{Accepted, By, DaemonLine, How, Probes, Reading, Served, TerminalPids};

/// The peer of `socket`, accepted as `accepted` says, read as the daemon reads one.
///
/// # Errors
///
/// Why it can't be told.
pub fn peer_of(socket: BorrowedFd<'_>, accepted: Accepted) -> Result<Peer, Refused> {
    bazhen_peer::of(socket, accepted.at, accepted.connector)
}

/// Probes that answer with these.
pub const fn probes<'a>(served: &'a Served, daemon_line: &'a DaemonLine) -> Probes<'a> {
    Probes {
        served,
        daemon_line,
    }
}

/// Terminals whose root processes, and the holders of them, are these; none is being respawned.
pub fn terminals(agents: &[(i32, AgentId)], shells: &[i32], runtimes: &[i32]) -> TerminalPids {
    TerminalPids {
        agents: agents.iter().cloned().collect(),
        shells: shells.iter().copied().collect(),
        runtimes: runtimes.iter().copied().collect(),
        respawning: HashMap::new(),
    }
}

/// An agent told by its terminal's root process, `pid`, among the caller's ancestors.
pub fn by_ancestry(pid: i32) -> How {
    How {
        pid,
        by: By::Ancestry,
    }
}

/// How `peer` is read among `terminals`.
pub fn reading_of(peer: &Peer, terminals: &TerminalPids, probes: Probes<'_>) -> Reading {
    crate::peer::reading_of(peer, terminals, probes)
}
