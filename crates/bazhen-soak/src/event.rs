//! What a soak run records, one JSON line each: the driver's records in `events.jsonl`, the echo
//! timer's in `echo.jsonl`, each worker's in `workers/<name>.jsonl`. Every number is an `f64`, as
//! the run wrote it: a count compares, adds and prints the same as it did in the judge it was first
//! judged by.
//!
//! What the driver holds to for the judge to be sound: a terminal's name is never reused, its
//! `open` is recorded once the daemon has made it, its `close` before the close is asked for, and
//! an attach's `t` once its snapshot has arrived.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A count as a record's number: exact below 2^53, as every count a run makes is.
#[must_use]
pub fn number(n: u64) -> f64 {
    let high = u32::try_from(n >> 32).unwrap_or(u32::MAX);
    let low = u32::try_from(n & u64::from(u32::MAX)).unwrap_or(0);
    f64::from(high) * 4_294_967_296.0 + f64::from(low)
}

/// Consecutive marker numbers, from the first to the last.
pub type MarkerRun = [f64; 2];

/// One record of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Event {
    /// Warm-up ends at `measure`; the run at `end`.
    Window {
        t: f64,
        phase: Phase,
    },
    /// The daemon has made a terminal: from here on it has a holder, a state and, unless it runs
    /// an agent, a worker.
    Open {
        t: f64,
        name: String,
        load: String,
    },
    Sample(Box<Sample>),
    /// The driver is about to close a terminal: its holder and program may end from here on.
    Close {
        t: f64,
        name: String,
    },
    /// The daemon went down or came back up; `why` says why a daemon no one killed went down.
    Daemon {
        t: f64,
        up: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    /// The marker numbers one attach saw, in its snapshot and then in its stream, as runs: `t`
    /// when its snapshot had arrived, `until` when its stream was last read.
    Attach {
        t: f64,
        until: f64,
        name: String,
        snapshot: Vec<MarkerRun>,
        stream: Vec<MarkerRun>,
    },
    /// A seam tried on a terminal whose output never paused long enough to compare.
    Unpaused {
        t: f64,
        name: String,
    },
    /// A viewer's screen compared cell by cell with the holder's own at the same offset.
    Seam {
        t: f64,
        name: String,
        equal: bool,
    },
    /// A keystroke typed through a view, until its echo came back; none if it never did.
    Echo {
        t: f64,
        ms: Option<f64>,
        flooding: bool,
    },
    /// A program still running after its holder closed.
    Orphan {
        t: f64,
        name: String,
        pid: f64,
    },
    Panic {
        t: f64,
        name: String,
        line: String,
    },
    Start {
        t: f64,
        name: String,
        pid: f64,
    },
    Probe {
        t: f64,
        name: String,
        ms: Option<f64>,
    },
    /// Every marker up to `n` has been written to the terminal, as its worker records.
    Marker {
        t: f64,
        name: String,
        n: f64,
    },
    /// A churn step the driver took, or tried to; one that failed says why.
    Step {
        t: f64,
        step: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    Hup {
        t: f64,
        name: String,
    },
    Exit {
        t: f64,
        name: String,
        why: String,
    },
    /// A large block of memory the daemon holds, from the first sample that saw it: one allocation
    /// that isn't an arena heap or a stack, or neighbours the kernel merged.
    #[serde(rename_all = "camelCase")]
    Mapping {
        t: f64,
        pid: f64,
        /// Its address, in hex.
        start: String,
        bytes: f64,
        rss: f64,
        /// How long the daemon had run.
        age_ms: f64,
        /// The file its first bytes were copied to, outside the run's directory.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        head: Option<String>,
        /// Why they weren't.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    /// A record of a kind the judge doesn't read, kept for its time: the run ends at the last
    /// record, whatever its kind.
    #[serde(skip)]
    Other {
        t: f64,
    },
}

/// The kinds of record the judge reads: every variant of [`Event`] but `Other`.
pub const JUDGED_KINDS: [&str; 18] = [
    "window", "open", "sample", "close", "daemon", "attach", "unpaused", "seam", "echo", "orphan",
    "panic", "start", "probe", "marker", "step", "hup", "exit", "mapping",
];

impl Event {
    /// When it was recorded.
    pub fn t(&self) -> f64 {
        match self {
            Self::Sample(sample) => sample.t,
            Self::Window { t, .. }
            | Self::Open { t, .. }
            | Self::Close { t, .. }
            | Self::Daemon { t, .. }
            | Self::Attach { t, .. }
            | Self::Unpaused { t, .. }
            | Self::Seam { t, .. }
            | Self::Echo { t, .. }
            | Self::Orphan { t, .. }
            | Self::Panic { t, .. }
            | Self::Start { t, .. }
            | Self::Probe { t, .. }
            | Self::Marker { t, .. }
            | Self::Step { t, .. }
            | Self::Hup { t, .. }
            | Self::Exit { t, .. }
            | Self::Mapping { t, .. }
            | Self::Other { t } => *t,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Measure,
    End,
}

/// What the driver read at one moment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub t: f64,
    /// When its readings began: the holders' listing, then the daemon's state. A terminal opened
    /// after this may be missing from both, though opened before `t`.
    pub listed: f64,
    /// Taken with the churn held, every churned thing settled: counts must be at baseline.
    pub settled: bool,
    /// None while the daemon is down.
    pub daemon: Option<DaemonSample>,
    /// Every holder alive, whether or not the daemon is up.
    pub holders: Vec<HolderSample>,
    /// Every terminal the daemon shows; empty while it is down.
    pub terminals: Vec<TerminalSample>,
    /// PTY masters the soak's holders and daemon hold.
    pub ptys: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonSample {
    pub pid: f64,
    pub rss: f64,
    pub fds: f64,
    /// A settled sample's fd count at each of its reads, in order: `fds` is the least of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fd_reads: Option<Vec<f64>>,
    /// Of the settled `fds`, how many are pidfds, where the OS names them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pidfds: Option<f64>,
    /// The pids of its live children at the read `fds` is from; none where a child came or went
    /// during every read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<f64>>,
    /// Its fds by kind at the read `fds` is from, host names taken out of paths.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fd_kinds: Option<BTreeMap<String, f64>>,
    /// Why no process could be named at the other end of its unix sockets, where none could.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peers_unknown: Option<String>,
    /// How long this daemon process has run.
    pub age_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HolderSample {
    pub name: String,
    pub pid: f64,
    pub load: String,
    /// None where the OS won't say.
    pub rss: Option<f64>,
    pub fds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fd_reads: Option<Vec<f64>>,
    pub engine_bytes: f64,
    pub engine_resets: f64,
}

/// A terminal as `/v1/state` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TerminalSample {
    pub name: String,
    pub load: String,
    pub state: String,
}
