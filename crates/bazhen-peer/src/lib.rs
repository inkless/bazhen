//! Who is at the other end of a connection to the daemon's socket: the process, its session, and
//! its ancestors, which the daemon matches against the terminals it runs to tell an agent's call
//! from the human's (foundation-design §9.1). Node can't read a Unix socket's peer credentials,
//! so the daemon asks this. It only reads: nothing here reaches a process.
//!
//! Every answer is whole or refused. A walk that stops at a process it can't read might have
//! passed an agent's terminal, and a peer that has gone, or whose pid another process now holds,
//! isn't the one the kernel named at accept: either would read as no agent's, so neither is
//! answered. Nor is a peer the kernel can't name, outside the daemon's PID namespace, as a host
//! process calling a daemon in a container is.
//!
//! It also names the Codex app-server above the caller, if there is one. Codex runs an agent's tool
//! commands in that server, which is in no terminal, so without it the daemon would take them for
//! the human's.
//!
//! The caller's environment is read for `CODEX_THREAD_ID` only, which the caller sets for itself.
//! One the kernel withholds only because the caller runs as another of this user's groups, as a
//! `newgrp` or `sg` shell does, is said to be withheld rather than refused: that says nothing of
//! Codex, and the daemon takes the thread the call presents instead.

pub mod listener;
pub mod tcp;

use std::cell::Cell;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io;
use std::os::fd::BorrowedFd;
use std::path::Path;
use std::thread;
use std::time::Duration;

#[cfg(target_os = "linux")]
use bazhen_holder::process::Credentials;
use bazhen_holder::{process, start_time};
use rustix::process::{Pid, geteuid};

pub use bazhen_pid::MAX_ANCESTORS;

/// The most processes read as holders of one TCP caller's socket. A socket is shared only by
/// inheritance or by passing it on, so a real caller's is held by one or a few.
pub const MAX_HOLDERS: usize = 16;

/// How many times `line_of` reads a caller's line before it refuses one that keeps changing.
pub const LINE_TRIES: usize = 8;

/// How long `line_of` waits after its first try, doubled after each one but the last: 127 ms in
/// all, over `LINE_TRIES`. An exiting process has no arguments to show from when it gives up its
/// memory until it hands its children on, which a loaded machine can stretch past a few tries
/// made back to back.
pub const FIRST_PAUSE: Duration = Duration::from_millis(1);

/// The process at the other end of a connection, its own name, the session it is in (`None` for one
/// led from outside the daemon's PID namespace, which no terminal the daemon runs can lead), what
/// its line says of Codex (`codex_of`) with the session its app-server is in, and every ancestor it
/// has, nearest first, through init or the first process of its PID namespace, each with its name:
/// read with its parent and its start, so it is the name of the process the walk named, as
/// `ps -o comm` shows it. Init's isn't read, so it is empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub pid: Pid,
    /// As `ps -o comm` shows it, lossily.
    pub name: String,
    pub session: Option<Pid>,
    pub codex_server: Option<Pid>,
    pub codex_server_session: Option<Pid>,
    pub environment_withheld: bool,
    pub ancestors: Vec<Pid>,
    /// Beside `ancestors`, one each, lossily: a name that isn't UTF-8 is no shell's.
    pub names: Vec<String>,
}

impl Peer {
    /// A caller at `pid` leading its own session, under `ancestors`, unnamed, with nothing of a
    /// harness's on its line: a process outside every agent's terminal, as a test makes one.
    #[must_use]
    pub fn unmarked(pid: Pid, ancestors: Vec<Pid>) -> Self {
        let names = vec![String::new(); ancestors.len()];
        Self {
            pid,
            name: String::new(),
            session: Some(pid),
            codex_server: None,
            codex_server_session: None,
            environment_withheld: false,
            ancestors,
            names,
        }
    }

    /// Whether this is sshd's own process, the one that opens what an `ssh -L` forwards: by its
    /// name, `sshd`, or since OpenSSH 9.8 that of a program sshd is split into, as `sshd-session`.
    /// A command run over ssh has sshd among its ancestors, and is no sshd. Any process may take
    /// such a name, so it may only ever cost a caller rights, never give it one.
    #[must_use]
    pub fn is_sshd(&self) -> bool {
        self.name == "sshd" || self.name.starts_with("sshd-")
    }
}

/// One line of decimals: the pid, the session or 0, the Codex app-server or 0, the app-server's
/// session or 0, 1 when the caller's environment was withheld or else 0, then each ancestor. A
/// daemon of another build would read these fields as other ones, the flag as an ancestor's pid;
/// the daemon installs and runs the reader of its own build, so the two always agree. The names
/// aren't printed: only this daemon reads them.
impl fmt::Display for Peer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let session = self.session.map_or(0, Pid::as_raw_pid);
        let codex_server = self.codex_server.map_or(0, Pid::as_raw_pid);
        let server_session = self.codex_server_session.map_or(0, Pid::as_raw_pid);
        let withheld = u8::from(self.environment_withheld);
        write!(
            f,
            "{} {session} {codex_server} {server_session} {withheld}",
            self.pid.as_raw_pid()
        )?;
        for ancestor in &self.ancestors {
            write!(f, " {}", ancestor.as_raw_pid())?;
        }
        Ok(())
    }
}

/// Why no peer is named.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    /// The socket isn't a connected Unix socket, or a process on the way can't be read.
    #[error("a process on the caller's line can't be read: {0}")]
    Unreadable(#[from] io::Error),
    /// Another user is at the other end, whom the daemon never serves.
    #[error("the caller runs as uid {uid}, another user")]
    Foreign { uid: u32 },
    /// The pid's process started after the connection was accepted, so it took a pid its caller
    /// gave up. Both times are in `started_by`'s unit.
    #[error(
        "the caller's pid is held by a process that started at {started}, \
         after the connection was accepted at {accepted}"
    )]
    Replaced { started: u64, accepted: u64 },
    /// The pinned connector's pid is held by a process that started at another time than the
    /// connector did, so it took the pid the connector gave up. Both in `started_by`'s unit.
    #[error(
        "the caller's pid is held by a process that started at {started}, not the one that \
         connected, which started at {pinned}"
    )]
    NotConnector { started: u64, pinned: u64 },
    /// The connector was read too long after the connection was accepted for the kernel's name
    /// for it to be trusted (`PIN_WITHIN`), as on a busy host: a connection made again may be
    /// read in time.
    #[error(
        "the process that connected was read {after_ms} ms after the connection was accepted, \
         past the {} ms it may be read within", PIN_WITHIN.as_millis()
    )]
    PinnedLate { after_ms: u64 },
    /// The walk went past `MAX_ANCESTORS` without reaching a process with no parent.
    #[error("the caller's ancestors go past {MAX_ANCESTORS} processes")]
    Endless,
    /// No socket in the connection tables is the caller's end: it has closed, or the connection
    /// isn't on this host's loopback.
    #[error("no socket on this host is the caller's end of the connection")]
    NoEnd,
    /// More than one socket in the tables is the caller's end, which can't be told apart.
    #[error("more than one socket on this host is listed as the caller's end of the connection")]
    Ambiguous,
    /// No process that holds the caller's socket can be read: only one this user can't read can
    /// hold it, or none does any more.
    #[error(
        "no process holding the caller's socket can be read ({unreadable} of this user's processes \
         can't be)"
    )]
    NoReadableHolder { unreadable: usize },
    /// More processes hold the caller's socket than are read for one request.
    #[error("{holders} processes hold the caller's socket, past the {MAX_HOLDERS} read")]
    TooManyHolders { holders: usize },
    /// A process that held the caller's socket didn't hold it any more once its line was read.
    #[error("the caller's socket changed hands while its holder was read")]
    HolderChanged,
    /// The caller's line didn't hold still while it was read, or its pid was taken meanwhile.
    #[error("a process on the caller's line can't be read: {0}")]
    Changed(&'static str),
}

impl Refused {
    /// Whether the caller was refused only for what changed while it was read, so that the same
    /// request may be read for sure if it is made again.
    #[must_use]
    pub fn is_race(&self) -> bool {
        matches!(
            self,
            Self::Replaced { .. }
                | Self::NotConnector { .. }
                | Self::PinnedLate { .. }
                | Self::HolderChanged
                | Self::Changed(_)
        )
    }
}

/// Whether the kernel's name for a Unix socket's peer can be a process other than the one that
/// connected, so that a reader pins the one it names when the connection is accepted (`connector`)
/// and reads that one on every call after (`of`). macOS's `LOCAL_PEERPID` names the peer socket's
/// last user: XNU sets it on every bind, connect, send, receive, poll and kqueue registration, so a
/// process the connection is handed to is named once it touches it. Linux's `SO_PEERCRED` names
/// the process that connected, for as long as the connection lasts.
pub const PINS_CONNECTOR: bool = cfg!(target_os = "macos");

/// The process the kernel names at the other end of a connection as it is accepted, and when it
/// started, in `started_by`'s unit: what every call on the connection is read as, as Linux reads
/// one as the process that connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Connector {
    pub pid: Pid,
    pub started: u64,
}

/// How long after a connection is accepted the kernel's name for its peer may be read as its
/// connector (`connector`). Past it, a process the connection was handed to since may have
/// touched it, and the reading is refused. The Rust daemon reads it within microseconds; the
/// bound was set for the TypeScript daemon, whose reader had to start and read within it.
pub const PIN_WITHIN: Duration = Duration::from_millis(500);

/// The process at the other end of `socket`, accepted at `accepted` (epoch microseconds), as the
/// kernel names it now, which the daemon reads as the connection is accepted, before it reads a
/// request on it: refused when now is past `accepted` and `PIN_WITHIN`.
///
/// On macOS that is the peer socket's last user (`PINS_CONNECTOR`): the process that connected,
/// unless another process touched the socket first. A process that started after `accepted` is
/// refused. So the assumption left is that no process that started before `accepted`, other than
/// the connector, touches the caller's socket between its connect and this read:
///
/// - in the connection's time in the listener's backlog, which nothing bounds but how fast the
///   daemon accepts (the Rust daemon tells a connection that waited at its cap to try again);
/// - then between the accept and this read: microseconds, and at most `PIN_WITHIN`.
///
/// Starts and `accepted` are wall-clock times. A clock set back between them makes either
/// direction wrong, which takes root, as setting the clock does: a process that started before
/// it can read as having started after `accepted`, and is refused; one that started after
/// `accepted`, before the clock was set back, can read as having started before it, and pass;
/// and a reading of the clock behind `accepted` reads as no time after it.
///
/// # Errors
///
/// `PinnedLate`, a race, when read past `PIN_WITHIN`; else as `of`.
pub fn connector(socket: BorrowedFd<'_>, accepted: u64) -> Result<Connector, Refused> {
    connector_by(socket, accepted, now_micros)
}

/// `connector`, with the time of its reading of the peer as `now` gives it, in epoch microseconds.
fn connector_by(
    socket: BorrowedFd<'_>,
    accepted: u64,
    now: impl FnOnce() -> u64,
) -> Result<Connector, Refused> {
    own_user(socket)?;
    let pid = bazhen_pid::peer_pid(socket)?;
    let after = Duration::from_micros(now().saturating_sub(accepted));
    let started = started(pid, accepted)?;
    if after > PIN_WITHIN {
        return Err(Refused::PinnedLate {
            after_ms: u64::try_from(after.as_millis()).unwrap_or(u64::MAX),
        });
    }
    Ok(Connector { pid, started })
}

/// Now, in epoch microseconds, rounded down: no later than any reading of the peer made after.
fn now_micros() -> u64 {
    let micros = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_micros());
    u64::try_from(micros).unwrap_or(u64::MAX)
}

impl From<bazhen_pid::Unwalked> for Refused {
    fn from(unwalked: bazhen_pid::Unwalked) -> Self {
        match unwalked {
            bazhen_pid::Unwalked::Unreadable(why) => Self::Unreadable(why),
            bazhen_pid::Unwalked::Endless => Self::Endless,
        }
    }
}

/// Who is at the other end of `socket`, accepted at `accepted` (epoch microseconds): `connector`,
/// as it was pinned when the connection was accepted, else as the kernel names the peer
/// (`bazhen_pid::peer_pid`). Where that name may be another process than the connector's
/// (`PINS_CONNECTOR`), a call with none pinned is refused. The process's start is read again once
/// the walk is done: a process that started since the connection was accepted, or since its
/// connector was pinned, holds a pid its caller gave up.
///
/// # Errors
///
/// As `Refused` says.
pub fn of(
    socket: BorrowedFd<'_>,
    accepted: u64,
    connector: Option<Connector>,
) -> Result<Peer, Refused> {
    own_user(socket)?;
    match connector {
        Some(Connector { pid, started }) => of_pinned(pid, accepted, Some(started)),
        None if PINS_CONNECTOR => Err(Refused::Unreadable(io::Error::other(
            "the process that connected wasn't read when the connection was accepted",
        ))),
        None => of_pid(bazhen_pid::peer_pid(socket)?, accepted),
    }
}

/// Refuses a socket whose peer is another user: the one the kernel recorded when it connected.
fn own_user(socket: BorrowedFd<'_>) -> Result<(), Refused> {
    let uid = bazhen_pid::peer_uid(socket)?;
    if uid != geteuid().as_raw() {
        return Err(Refused::Foreign { uid });
    }
    Ok(())
}

/// Who `pid` is, as `of` reads a socket's peer: its session, its line and what that says of
/// Codex, with its start pinned across the walk and no later than `accepted` (epoch microseconds).
///
/// # Errors
///
/// As `Refused` says.
pub fn of_pid(pid: Pid, accepted: u64) -> Result<Peer, Refused> {
    of_pinned(pid, accepted, None)
}

/// `of_pid`, where `pid`'s start must also be `pinned`, when it is given.
fn of_pinned(pid: Pid, accepted: u64, pinned: Option<u64>) -> Result<Peer, Refused> {
    let started = started(pid, accepted)?;
    // Where starts are microseconds, as on macOS, a pid taken since the pin started after
    // `accepted`, which `started` already refuses; this holds where they aren't, and when the
    // clock was set back.
    if let Some(pinned) = pinned.filter(|&pinned| pinned != started) {
        return Err(Refused::NotConnector { started, pinned });
    }
    let replaced = || Refused::Replaced {
        started,
        accepted: started_by(accepted),
    };
    let (ancestors, names, codex) =
        line_of(pid, step, own_args, own_environ, own_session, thread::sleep)?;
    let peer = Peer {
        pid,
        name: name_of(pid)?,
        session: bazhen_pid::session(Some(pid))?,
        codex_server: codex.server,
        codex_server_session: codex.server_session,
        environment_withheld: codex.environment_withheld,
        ancestors,
        names,
    };
    if self::started(pid, accepted)? != started {
        return Err(replaced());
    }
    Ok(peer)
}

/// Who `candidate` is, a process that may hold a loopback caller's socket unseen: its session, its
/// line and what that says of Codex, as `of_pid` reads them, with its start pinned to the one the
/// scan read. Its environment, which the kernel hides for a process that isn't dumpable, is taken
/// as withheld where it is denied; its arguments are still read.
///
/// # Errors
///
/// `Changed` when it went, or is exiting, or another process took its pid, after the scan read it,
/// which another reading may read for sure; else as `Refused` says, a process on its line that can't
/// be read included.
#[cfg(target_os = "linux")]
pub fn candidate_of(candidate: tcp::Candidate) -> Result<Peer, Refused> {
    candidate_by(candidate, stat_of)
}

/// `candidate_of`, each process's `stat` read by `stat`. An exiting process shows no arguments, for
/// as long as it takes to give up its memory, so it is refused at once rather than read until its
/// line holds still.
#[cfg(target_os = "linux")]
fn candidate_by(
    candidate: tcp::Candidate,
    stat: impl Fn(Pid) -> io::Result<Vec<u8>>,
) -> Result<Peer, Refused> {
    let pid = candidate.pid;
    let moved = Cell::new(false);
    let step = |at: Pid| {
        let stat = stat(at)?;
        if at == pid && start_time::is_exiting(&stat) {
            return Err(io::Error::other(format!("process {at:?} is exiting")));
        }
        step_in(at, &stat)
    };
    let pinned = |at: Pid| {
        let read = step(at);
        if at == pid && !matches!(&read, Ok(read) if read.started == candidate.started) {
            moved.set(true);
        }
        read
    };
    let environ = |at: Pid| match own_environ(at) {
        Err(denied) if at == pid && denied.kind() == io::ErrorKind::PermissionDenied => Ok(None),
        read => read,
    };
    let line = line_of(pid, pinned, own_args, environ, own_session, thread::sleep);
    let session = bazhen_pid::session(Some(pid));
    let name = name_of(pid);
    if moved.get() || !step(pid).is_ok_and(|now| now.started == candidate.started) {
        return Err(Refused::Changed(
            "a process that may hold the caller's socket went while it was read",
        ));
    }
    let (ancestors, names, codex) = line?;
    Ok(Peer {
        pid,
        name: name?,
        session: session?,
        codex_server: codex.server,
        codex_server_session: codex.server_session,
        environment_withheld: codex.environment_withheld,
        ancestors,
        names,
    })
}

/// `accepted`, in epoch microseconds, in the unit a process's start is compared with it: whole
/// seconds on Linux, rounded up, since the start the kernel gives there is the boot time in whole
/// seconds plus clock ticks since; microseconds on macOS, which keeps a start to the microsecond.
#[must_use]
pub fn started_by(accepted: u64) -> u64 {
    if cfg!(target_os = "macos") {
        accepted
    } else {
        accepted.div_ceil(1_000_000)
    }
}

/// When `pid`'s process started, in `started_by`'s unit, refused when that was after `accepted`.
fn started(pid: Pid, accepted: u64) -> Result<u64, Refused> {
    let started = start_of(pid).map_err(|e| Refused::Unreadable(io::Error::other(e)))?;
    let accepted = started_by(accepted);
    if started > accepted {
        return Err(Refused::Replaced { started, accepted });
    }
    Ok(started)
}

/// When `pid`'s process started, in epoch seconds.
#[cfg(target_os = "linux")]
fn start_of(pid: Pid) -> Result<u64, start_time::StartTimeError> {
    start_time::of(pid).map(u64::from)
}

/// When `pid`'s process started, in epoch microseconds.
#[cfg(target_os = "macos")]
fn start_of(pid: Pid) -> Result<u64, start_time::StartTimeError> {
    start_time::epoch_micros(pid)
}

/// What one read of a process says of its place on a line: its parent, when it started, in the
/// finest unit the OS keeps, which a process that took its pid since would show another of, and
/// its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub parent: Option<Pid>,
    pub started: u64,
    pub name: String,
}

/// A process a walk passed, as its step read it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Walked {
    pid: Pid,
    started: u64,
    name: String,
}

/// `pid`'s ancestors as `parent` names them, nearest first, through init or a process with no
/// parent.
///
/// # Errors
///
/// `Unreadable` when a process on the way can't be read, and `Endless` past `MAX_ANCESTORS`.
pub fn ancestors(
    pid: Pid,
    parent: impl Fn(Pid) -> io::Result<Option<Pid>>,
) -> Result<Vec<Pid>, Refused> {
    Ok(bazhen_pid::ancestors(pid, parent)?)
}

/// `pid` and its ancestors as `step` reads each, nearest first, through init or a process with no
/// parent, with when each started and its name; init, which no process can take over, isn't read.
///
/// # Errors
///
/// As `ancestors`.
fn walk(pid: Pid, step: impl Fn(Pid) -> io::Result<Step>) -> Result<Vec<Walked>, Refused> {
    let walked = bazhen_pid::walk(
        pid,
        |at| {
            step(at).map(
                |Step {
                     parent,
                     started,
                     name,
                 }| (parent, (started, name)),
            )
        },
        (0, String::new()),
    )?;
    Ok(walked
        .into_iter()
        .map(|(pid, (started, name))| Walked { pid, started, name })
        .collect())
}

/// `pid`'s parent and start in clock ticks since boot, from one read of its `stat`, and its name. A
/// zombie has already handed its children on, so it is on no line.
#[cfg(target_os = "linux")]
fn step(pid: Pid) -> io::Result<Step> {
    step_in(pid, &stat_of(pid)?)
}

#[cfg(target_os = "linux")]
fn stat_of(pid: Pid) -> io::Result<Vec<u8>> {
    std::fs::read(format!("/proc/{}/stat", pid.as_raw_pid()))
}

/// What `pid`'s `stat` says of its place on a line, with its name.
#[cfg(target_os = "linux")]
fn step_in(pid: Pid, stat: &[u8]) -> io::Result<Step> {
    if start_time::has_exited(stat) {
        return Err(io::Error::other(format!("process {pid:?} has exited")));
    }
    let unread = |what: &str| io::Error::other(format!("process {pid:?} names no {what}"));
    let parent = start_time::parent_field(stat).ok_or_else(|| unread("parent"))?;
    let started = start_time::start_ticks(stat).ok_or_else(|| unread("start"))?;
    Ok(Step {
        parent: Pid::from_raw(parent),
        started,
        name: name_of(pid)?,
    })
}

/// `pid`'s parent, its start in epoch microseconds, the finest that macOS keeps, and its name.
#[cfg(target_os = "macos")]
fn step(pid: Pid) -> io::Result<Step> {
    Ok(Step {
        parent: process::parent(pid)?,
        started: start_of(pid).map_err(io::Error::other)?,
        name: name_of(pid)?,
    })
}

/// `pid`'s name, as `ps -o comm` shows it. It is read apart from the process's start, so a process
/// that took the pid, or renamed itself, between the two shows on the walk after.
fn name_of(pid: Pid) -> io::Result<String> {
    Ok(process::comm(pid)?.to_string_lossy().into_owned())
}

/// Whether `args` are a Codex app-server's: `codex`, by the file name of `argv[0]`, with
/// `app-server` as one of its arguments, whole. The TUI's `--remote unix:///…/app-server-control.sock`
/// only contains it.
#[must_use]
pub fn is_codex_app_server(args: &[OsString]) -> bool {
    let Some((binary, rest)) = args.split_first() else {
        return false;
    };
    let named = Path::new(binary).file_name().is_some_and(|name| {
        name == OsStr::new("codex") || name.as_encoded_bytes().starts_with(b"codex-")
    });
    named && rest.iter().any(|arg| arg == "app-server")
}

/// The first of `line` that is a Codex app-server, as `args` reads each one's arguments: `None`
/// for another user's process, which this user's Codex never is.
///
/// # Errors
///
/// `Unreadable` when a process of this user can't be read: it might have been the server.
pub fn codex_server(
    line: &[Pid],
    args: impl Fn(Pid) -> io::Result<Option<Vec<OsString>>>,
) -> Result<Option<Pid>, Refused> {
    for &pid in line {
        match args(pid)? {
            Some(args) if args.is_empty() => {
                return Err(Refused::Unreadable(io::Error::other(format!(
                    "process {pid:?} shows no arguments"
                ))));
            }
            Some(args) if is_codex_app_server(&args) => return Ok(Some(pid)),
            _ => {}
        }
    }
    Ok(None)
}

/// Whether a Codex app-server of this user's runs in the session `leader` leads now. One app-server
/// serves every thread on its Codex home, and whatever it runs is in its session, so in a session
/// that holds one, being in the session says nothing of whose process a caller is.
///
/// # Errors
///
/// `Unreadable` when the processes can't be listed, or one of this user's can't be read: it might
/// have been the server.
pub fn codex_server_in(leader: Pid) -> Result<bool, Refused> {
    use tcp::ProcView as _;
    #[cfg(target_os = "linux")]
    let (view, gone) = (tcp::Proc, tcp::gone_from_proc);
    #[cfg(target_os = "macos")]
    let (view, gone) = (tcp::Libproc, tcp::gone_from_libproc);
    server_in_session(
        leader,
        view.processes()?,
        |pid| bazhen_pid::session(Some(pid)),
        own_args,
        gone,
    )
}

/// `codex_server_in`, over `pids` as `session` and `args` read each, `gone` telling a process that
/// has gone from one that can't be read. One showing no arguments has exited, or is exiting, and
/// serves no thread.
fn server_in_session(
    leader: Pid,
    pids: Vec<Pid>,
    session: impl Fn(Pid) -> io::Result<Option<Pid>>,
    args: impl Fn(Pid) -> io::Result<Option<Vec<OsString>>>,
    gone: impl Fn(&io::Error) -> bool,
) -> Result<bool, Refused> {
    for pid in pids {
        match session(pid) {
            Ok(Some(of)) if of == leader => {}
            Ok(_) => continue,
            Err(e) if gone(&e) => continue,
            Err(e) => return Err(e.into()),
        }
        match args(pid) {
            Ok(Some(args)) if is_codex_app_server(&args) => return Ok(true),
            Ok(_) => {}
            Err(e) if gone(&e) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(false)
}

/// What a caller's line says of Codex: the app-server nearest the caller, or else the caller
/// itself when its environment names a Codex thread; the session that app-server is in, where one
/// is on the line and its session is led inside this PID namespace; and whether the caller's
/// environment was withheld.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Codex {
    pub server: Option<Pid>,
    pub server_session: Option<Pid>,
    pub environment_withheld: bool,
}

/// The Codex app-server nearest the caller on `line` (`codex_server`), or else the caller itself
/// when the environment it started with, as `environ` reads it, names a Codex thread: a command
/// Codex ran that left the server's tree, as one backgrounded by a shell that has exited. An
/// environment `environ` reads as `None` was withheld, and marks no caller. An app-server on the
/// line has its session read by `session`: one in an agent's terminal's session was started from
/// that terminal, and one in another runs above it.
///
/// # Errors
///
/// `Unreadable` when a process of this user on the line, the caller's environment, or the
/// app-server's session can't be read.
pub fn codex_of(
    line: &[Pid],
    args: impl Fn(Pid) -> io::Result<Option<Vec<OsString>>>,
    environ: impl Fn(Pid) -> io::Result<Option<Vec<OsString>>>,
    session: impl Fn(Pid) -> io::Result<Option<Pid>>,
) -> Result<Codex, Refused> {
    let Some(&caller) = line.first() else {
        return Ok(Codex {
            server: None,
            server_session: None,
            environment_withheld: false,
        });
    };
    // First: a caller that exits after it is read leaves a zombie whose environment is empty and
    // whose arguments are too, which the walk then refuses.
    let environment = environ(caller)?;
    let marked = environment
        .iter()
        .flatten()
        .any(|var| var.as_encoded_bytes().starts_with(b"CODEX_THREAD_ID="));
    let on_line = codex_server(line, args)?;
    let server_session = on_line.map(session).transpose()?.flatten();
    Ok(Codex {
        server: on_line.or(marked.then_some(caller)),
        server_session,
        environment_withheld: environment.is_none(),
    })
}

/// `pid`'s ancestors, their names beside them, and what its line says of Codex, as `step`, `args`,
/// `environ` and `session` read them, from a line that held still while it was read: walked, each
/// process on it read, then walked again, and answered only when both walks name the same
/// processes, each by its pid, its start and its name, and every read succeeded.
///
/// A process that exits leaves the line: it shows no arguments from when it gives up its memory,
/// and the kernel hands its children to another parent before it is a zombie, after which its pid
/// says nothing of the caller. So a read that fails, or a second walk that differs, is tried again
/// from the caller, `pause`d for `FIRST_PAUSE`, doubled after each try, up to `LINE_TRIES` times,
/// and never pieced together from two walks: a process that took a pid meanwhile is on neither
/// walk of a try that is answered. What is answered is the line a caller connecting a moment later
/// would be read with. The caller is the one process that has to stay. A read of it that fails is
/// taken for its exit, and refused then, with no pause: a process that has exited never comes back,
/// so a try after could only read one that took its pid. That refuses a rare caller a try after
/// would have answered, one whose leader shows as a zombie for the moment another of its threads
/// takes its place by an `exec`, which is the safe way to be wrong. So the first read of the
/// caller, before any pause, says when it started, and a read of it on any walk after, of any try,
/// that says another time is of a process that took the pid its caller gave up.
///
/// # Errors
///
/// `Unreadable` when the caller can't be read or its pid changed hands, or no try held still: then
/// the last try's refusal, or that its walks differed.
pub fn line_of(
    pid: Pid,
    step: impl Fn(Pid) -> io::Result<Step>,
    args: impl Fn(Pid) -> io::Result<Option<Vec<OsString>>>,
    environ: impl Fn(Pid) -> io::Result<Option<Vec<OsString>>>,
    session: impl Fn(Pid) -> io::Result<Option<Pid>>,
    pause: impl Fn(Duration),
) -> Result<(Vec<Pid>, Vec<String>, Codex), Refused> {
    let caller = Cell::new(None);
    let replaced = Cell::new(false);
    let gone = Cell::new(false);
    let step = |at: Pid| {
        let read = match step(at) {
            Ok(read) => read,
            Err(e) if at == pid => {
                gone.set(true);
                return Err(io::Error::other(format!(
                    "the caller can't be read (it may have exited): {e}"
                )));
            }
            Err(e) => return Err(e),
        };
        if at == pid {
            let pinned = caller.get().unwrap_or(read.started);
            caller.set(Some(pinned));
            replaced.set(replaced.get() || pinned != read.started);
        }
        Ok(read)
    };
    let mut refused = Refused::Endless;
    let mut wait = FIRST_PAUSE;
    for tried in 1..=LINE_TRIES {
        let read = walk(pid, step).and_then(|walked| {
            let line: Vec<Pid> = walked.iter().map(|at| at.pid).collect();
            let codex = codex_of(&line, &args, &environ, &session)?;
            Ok((walked, codex))
        });
        let read = read.and_then(|read| Ok((walk(pid, step)?, read)));
        if replaced.get() {
            return Err(Refused::Changed(
                "the caller's pid was taken by another process while its line was read",
            ));
        }
        refused = match read {
            Ok((again, (walked, codex))) if again == walked => {
                let (ancestors, names) = walked
                    .into_iter()
                    .skip(1)
                    .map(|at| (at.pid, at.name))
                    .unzip();
                return Ok((ancestors, names, codex));
            }
            Ok(_) => Refused::Changed("the caller's line changed while it was read"),
            Err(refused) => refused,
        };
        if gone.get() {
            return Err(refused);
        }
        if tried < LINE_TRIES {
            pause(wait);
            wait = wait.saturating_mul(2);
        }
    }
    Err(refused)
}

/// Whether the kernel withholds a process's environment, its `environ` file `owner`'s, from a
/// reader with credentials `ours` for the process's group alone. The kernel shows it only to a
/// reader whose filesystem uid is the process's real, effective and saved uid, whose filesystem gid
/// is its real, effective and saved gid, and only while the process is dumpable
/// (`__ptrace_may_access`), and a process that isn't dumpable has its `environ` owned by root.
/// So: `owner` is our filesystem uid, all four of its uids are that uid, and all four of its gids
/// are one group that isn't our filesystem gid, as a `newgrp` or `sg` shell's are. Gids that
/// differ among themselves are a set-group-id program's, and are not taken for this.
#[cfg(target_os = "linux")]
fn withheld_for_group(owner: u32, theirs: Credentials, ours: Credentials) -> bool {
    let [.., uid] = ours.uids;
    let [.., gid] = ours.gids;
    let [group, ..] = theirs.gids;
    owner == uid && theirs.uids == [uid; 4] && theirs.gids == [group; 4] && group != gid
}

/// `read`, or `None` when it was denied and `withholds` says the denial is the group's
/// (`withheld_for_group`). Any other error stays one.
///
/// # Errors
///
/// `read`'s error, unless it was withheld; or `withholds`'s.
#[cfg(target_os = "linux")]
fn withheld_or(
    read: io::Result<Vec<OsString>>,
    withholds: impl FnOnce() -> io::Result<bool>,
) -> io::Result<Option<Vec<OsString>>> {
    match read {
        Ok(vars) => Ok(Some(vars)),
        Err(denied) if denied.kind() == io::ErrorKind::PermissionDenied => {
            if withholds()? {
                Ok(None)
            } else {
                Err(denied)
            }
        }
        Err(other) => Err(other),
    }
}

/// `pid`'s environment, or `None` when the kernel withholds it for `pid`'s group alone.
#[cfg(target_os = "linux")]
fn own_environ(pid: Pid) -> io::Result<Option<Vec<OsString>>> {
    withheld_or(process::environ(pid), || group_withholds(pid))
}

/// `pid`'s environment. macOS denies another process's environment by rules of its own, none of
/// them taken for withholding.
#[cfg(target_os = "macos")]
fn own_environ(pid: Pid) -> io::Result<Option<Vec<OsString>>> {
    process::environ(pid).map(Some)
}

/// Whether the kernel withholds `pid`'s environment from this process for `pid`'s group alone.
#[cfg(target_os = "linux")]
fn group_withholds(pid: Pid) -> io::Result<bool> {
    withholds_from(pid, process::credentials(rustix::process::getpid())?)
}

/// Whether the kernel withholds `pid`'s environment from a reader with credentials `ours` for
/// `pid`'s group alone.
#[cfg(target_os = "linux")]
fn withholds_from(pid: Pid, ours: Credentials) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    let owner = std::fs::metadata(format!("/proc/{}/environ", pid.as_raw_pid()))?.uid();
    Ok(withheld_for_group(owner, process::credentials(pid)?, ours))
}

fn own_session(pid: Pid) -> io::Result<Option<Pid>> {
    bazhen_pid::session(Some(pid))
}

/// `pid`'s arguments when it runs as this user, else `None`.
fn own_args(pid: Pid) -> io::Result<Option<Vec<OsString>>> {
    if process::uid(pid)? != geteuid().as_raw() {
        return Ok(None);
    }
    process::args(pid).map(Some)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::os::fd::{AsFd as _, OwnedFd};
    use std::os::unix::net::UnixStream;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use rustix::process::{getpid, getppid, getsid};

    use super::*;

    fn pid(raw: i32) -> Pid {
        Pid::from_raw(raw).unwrap()
    }

    /// Now, in epoch microseconds, rounded up, as a connection accepted now was accepted by.
    fn now() -> u64 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        u64::try_from(nanos.div_ceil(1000)).unwrap()
    }

    /// A parent table: a pid not in it can't be read, and one mapped to 0 has no parent.
    fn table(parents: &[(i32, i32)]) -> impl Fn(Pid) -> io::Result<Option<Pid>> + use<> {
        let parents: HashMap<i32, i32> = parents.iter().copied().collect();
        move |p| match parents.get(&p.as_raw_pid()) {
            Some(&parent) => Ok(Pid::from_raw(parent)),
            None => Err(io::Error::other("gone")),
        }
    }

    #[test]
    fn takes_only_what_changed_while_the_caller_was_read_for_a_race() {
        let refusals = [
            Refused::Replaced {
                started: 2,
                accepted: 1,
            },
            Refused::NotConnector {
                started: 2,
                pinned: 1,
            },
            Refused::HolderChanged,
            Refused::Changed("moved"),
            Refused::Unreadable(io::Error::other("denied")),
            Refused::PinnedLate { after_ms: 501 },
            Refused::Foreign { uid: 0 },
            Refused::Endless,
            Refused::NoEnd,
            Refused::Ambiguous,
            Refused::NoReadableHolder { unreadable: 1 },
            Refused::TooManyHolders { holders: 17 },
        ];
        assert_eq!(
            refusals.map(|r| r.is_race()),
            [
                true, true, true, true, false, true, false, false, false, false, false, false
            ]
        );
    }
    #[test]
    fn walks_the_ancestors_nearest_first_through_init() {
        let walked = ancestors(pid(50), table(&[(50, 40), (40, 30), (30, 1)])).unwrap();
        assert_eq!(walked, [pid(40), pid(30), pid(1)]);
    }

    #[test]
    fn ends_the_walk_at_a_process_with_no_parent() {
        let walked = ancestors(pid(50), table(&[(50, 40), (40, 0)])).unwrap();
        assert_eq!(walked, [pid(40)]);
    }

    #[test]
    fn refuses_a_walk_through_a_process_it_can_t_read() {
        let walked = ancestors(pid(50), table(&[(50, 40)]));
        assert!(matches!(walked, Err(Refused::Unreadable(_))));
    }

    #[test]
    fn says_why_it_refused_on_one_line() {
        let reasons = [
            Refused::Unreadable(io::Error::other("no process 4242")),
            Refused::Foreign { uid: 1001 },
            Refused::Replaced {
                started: 1_794_630_123,
                accepted: 1_794_630_100,
            },
            Refused::Endless,
            Refused::NotConnector {
                started: 1_794_630_100_000_001,
                pinned: 1_794_630_100_000_000,
            },
            Refused::PinnedLate { after_ms: 501 },
        ]
        .map(|refused| refused.to_string());
        assert_eq!(
            reasons,
            [
                "a process on the caller's line can't be read: no process 4242",
                "the caller runs as uid 1001, another user",
                "the caller's pid is held by a process that started at 1794630123, \
                 after the connection was accepted at 1794630100",
                "the caller's ancestors go past 256 processes",
                "the caller's pid is held by a process that started at 1794630100000001, not the \
                 one that connected, which started at 1794630100000000",
                "the process that connected was read 501 ms after the connection was accepted, \
                 past the 500 ms it may be read within",
            ],
        );
    }

    #[test]
    fn refuses_a_cycle() {
        let walked = ancestors(pid(50), table(&[(50, 60), (60, 50)]));
        assert!(matches!(walked, Err(Refused::Endless)));
    }

    #[test]
    fn names_this_process_its_session_and_parent_at_the_other_end_of_its_own_pair() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let accepted = now();
        let connector = connector(ours.as_fd(), accepted).unwrap();
        let peer = of(ours.as_fd(), accepted, Some(connector)).unwrap();
        assert_eq!(connector.pid, getpid());
        assert_eq!(
            (peer.pid, peer.session, peer.ancestors.first().copied()),
            (getpid(), Some(getsid(None).unwrap()), getppid()),
        );
    }

    #[test]
    fn reads_the_kernel_s_peer_with_no_connector_pinned_only_where_it_names_the_one_that_connected()
    {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let read = of(ours.as_fd(), now(), None);
        if PINS_CONNECTOR {
            assert!(matches!(read, Err(Refused::Unreadable(_))), "{read:?}");
        } else {
            assert_eq!(read.unwrap().pid, getpid());
        }
    }

    #[test]
    fn refuses_a_peer_whose_process_started_after_the_connection_was_accepted() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let before_this_process = 0;
        assert!(matches!(
            connector(ours.as_fd(), before_this_process),
            Err(Refused::Replaced { .. })
        ));
        assert!(matches!(
            of_pid(getpid(), before_this_process),
            Err(Refused::Replaced { .. })
        ));
    }

    #[test]
    fn refuses_a_connector_whose_pid_is_held_by_a_process_that_started_at_another_time() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let accepted = now();
        let pinned = connector(ours.as_fd(), accepted).unwrap();
        let another = Connector {
            started: pinned.started - 1,
            ..pinned
        };
        let read = of(ours.as_fd(), accepted, Some(another));
        assert!(
            matches!(read, Err(Refused::NotConnector { started, pinned })
                if started == pinned + 1),
            "{read:?}"
        );
    }

    #[test]
    fn refuses_a_connector_read_past_the_time_it_may_be_read_within_after_the_accept() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let accepted = now();
        let within = u64::try_from(PIN_WITHIN.as_micros()).unwrap();
        let on_time = connector_by(ours.as_fd(), accepted, || accepted + within);
        let late = connector_by(ours.as_fd(), accepted, || accepted + within + 1000);
        assert_eq!(on_time.unwrap().pid, getpid());
        assert!(
            matches!(late, Err(Refused::PinnedLate { after_ms: 501 })),
            "{late:?}"
        );
    }

    /// The child ran before the connection was accepted, so no start time tells it from the
    /// connector: only the pin does. On macOS the kernel names the child once it writes to its end.
    #[test]
    fn reads_a_call_as_the_process_that_connected_though_it_handed_its_end_to_another_since() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let mut child = std::process::Command::new("sh")
            .args(["-c", "read _; printf x; read _"])
            .stdin(std::process::Stdio::piped())
            .stdout(OwnedFd::from(theirs))
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let accepted = now();
        let pinned = connector(ours.as_fd(), accepted).unwrap();
        std::io::Write::write_all(&mut stdin, b"\n").unwrap();
        let mut byte = [0u8];
        std::io::Read::read_exact(&mut (&ours), &mut byte).unwrap();
        let read = of(ours.as_fd(), accepted, Some(pinned));
        drop(stdin);
        child.wait().unwrap();
        assert_eq!(read.unwrap().pid, getpid());
    }

    #[test]
    fn prints_one_line_of_the_pid_the_session_no_codex_server_no_withholding_and_each_ancestor() {
        let peer = Peer {
            pid: pid(50),
            name: "curl".to_owned(),
            session: Some(pid(45)),
            codex_server: None,
            codex_server_session: None,
            environment_withheld: false,
            ancestors: vec![pid(40), pid(1)],
            names: strings(&["sh", ""]),
        };
        assert_eq!(peer.to_string(), "50 45 0 0 0 40 1");
    }

    #[test]
    fn knows_sshds_own_process_by_its_name_and_no_other_nor_a_command_under_it() {
        let named = |name: &str| {
            let peer = Peer {
                name: name.to_owned(),
                names: strings(&["sshd-session", "sshd", ""]),
                ..Peer::unmarked(pid(50), vec![pid(40), pid(30), pid(1)])
            };
            peer.is_sshd()
        };
        assert_eq!(["sshd", "sshd-session", "sshd-auth"].map(named), [true; 3]);
        assert_eq!(
            ["", "ssh", "ssh-agent", "sshdx", "my-sshd", "socat", "curl"].map(named),
            [false; 7]
        );
    }

    #[test]
    fn names_the_process_it_reads_beside_its_ancestors() {
        let comm = name_of(getpid()).unwrap();
        assert_eq!(of_pid(getpid(), now()).unwrap().name, comm);
    }

    #[test]
    fn prints_0_for_a_session_led_from_outside_the_namespace() {
        let peer = Peer {
            pid: pid(50),
            name: "curl".to_owned(),
            session: None,
            codex_server: Some(pid(40)),
            codex_server_session: None,
            environment_withheld: false,
            ancestors: vec![pid(40), pid(1)],
            names: strings(&["sh", ""]),
        };
        assert_eq!(peer.to_string(), "50 0 40 0 0 40 1");
    }

    #[test]
    fn prints_the_codex_server_and_its_session_before_the_ancestors() {
        let peer = Peer {
            pid: pid(50),
            name: "curl".to_owned(),
            session: Some(pid(50)),
            codex_server: Some(pid(40)),
            codex_server_session: Some(pid(30)),
            environment_withheld: false,
            ancestors: vec![pid(40), pid(1)],
            names: strings(&["sh", ""]),
        };
        assert_eq!(peer.to_string(), "50 50 40 30 0 40 1");
    }

    #[test]
    fn prints_1_after_the_codex_server_and_its_session_for_a_withheld_environment() {
        let peer = Peer {
            pid: pid(50),
            name: "curl".to_owned(),
            session: Some(pid(45)),
            codex_server: None,
            codex_server_session: None,
            environment_withheld: true,
            ancestors: vec![pid(40), pid(1)],
            names: strings(&["sh", ""]),
        };
        assert_eq!(peer.to_string(), "50 45 0 0 1 40 1");
    }

    fn strings(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn knows_a_codex_app_server_by_its_binary_and_its_whole_subcommand() {
        for args in [
            &[
                "/h/.codex/packages/app-server-daemon/releases/0.169.0/bin/codex",
                "app-server",
                "--listen",
                "unix://",
                "--managed-daemon",
            ][..],
            &["codex", "app-server"],
            &["codex", "-c", "x=1", "app-server", "--listen", "stdio://"],
            &[
                "/opt/codex-x86_64-unknown-linux-musl",
                "app-server",
                "--listen",
                "unix://",
            ],
            &["codex-aarch64-apple-darwin", "app-server"],
            &[
                "/h/.codex/packages/app-server-daemon/releases/0.169.0/bin/codex",
                "app-server",
                "daemon",
                "pid-update-loop",
            ],
        ] {
            assert!(is_codex_app_server(&os(args)), "{args:?}");
        }
    }

    #[test]
    fn takes_no_other_process_for_a_codex_app_server() {
        for args in [
            &[
                "codex",
                "resume",
                "t",
                "--remote",
                "unix:///h/.codex/app-server-control/app-server-control.sock",
            ][..],
            &["codex"],
            &[
                "node",
                "/usr/lib/node_modules/@openai/codex/bin/codex.js",
                "app-server",
            ],
            &["/bin/codex-app-server", "app-server2"],
            &["/bin/notcodex", "app-server"],
            &["/bin/codexx", "app-server"],
            &["/bin/codex-x86_64", "app-server-control"],
            &["bash", "-lc", "codex app-server"],
            &["app-server"],
            &[],
        ] {
            assert!(!is_codex_app_server(&os(args)), "{args:?}");
        }
    }

    /// Arguments by pid: a pid not in it can't be read, and one mapped to `None` is another user's.
    fn argv(
        table: &[(i32, Option<&[&str]>)],
    ) -> impl Fn(Pid) -> io::Result<Option<Vec<OsString>>> + use<> {
        let table: HashMap<i32, Option<Vec<OsString>>> =
            table.iter().map(|(p, a)| (*p, a.map(os))).collect();
        move |p| match table.get(&p.as_raw_pid()) {
            Some(args) => Ok(args.clone()),
            None => Err(io::Error::other("gone")),
        }
    }

    const SERVER: &[&str] = &["/r/bin/codex", "app-server", "--listen", "unix://"];

    #[test]
    fn names_the_nearest_codex_app_server_on_the_line() {
        let table = argv(&[
            (50, Some(&["bash", "-lc", "bazhen devices"])),
            (40, Some(SERVER)),
            (30, Some(SERVER)),
            (1, None),
        ]);
        let line = [pid(50), pid(40), pid(30), pid(1)];
        assert_eq!(codex_server(&line, table).unwrap(), Some(pid(40)));
    }

    #[test]
    fn names_the_caller_itself_when_it_is_the_server() {
        let table = argv(&[(40, Some(SERVER)), (1, None)]);
        assert_eq!(
            codex_server(&[pid(40), pid(1)], table).unwrap(),
            Some(pid(40))
        );
    }

    #[test]
    fn names_no_server_on_a_line_without_one() {
        let table = argv(&[
            (50, Some(&["bazhen", "devices"])),
            (40, Some(&["fish"])),
            (1, None),
        ]);
        assert_eq!(
            codex_server(&[pid(50), pid(40), pid(1)], table).unwrap(),
            None
        );
    }

    #[test]
    fn skips_another_user_s_process_without_reading_it() {
        let table = argv(&[(50, Some(&["bazhen", "devices"])), (40, None), (1, None)]);
        assert_eq!(
            codex_server(&[pid(50), pid(40), pid(1)], table).unwrap(),
            None
        );
    }

    #[test]
    fn refuses_a_line_through_a_process_of_this_user_with_no_arguments() {
        let table = argv(&[
            (50, Some(&["bazhen", "devices"])),
            (40, Some(&[])),
            (1, None),
        ]);
        let read = codex_server(&[pid(50), pid(40), pid(1)], table);
        assert!(matches!(read, Err(Refused::Unreadable(_))));
    }

    #[test]
    fn marks_a_caller_whose_environment_names_a_codex_thread_though_no_server_is_above_it() {
        let line = [pid(50), pid(1)];
        let table = || argv(&[(50, Some(&["bazhen", "devices"])), (1, None)]);
        let env = |vars: &'static [&'static str]| move |_: Pid| Ok(Some(os(vars)));
        assert_eq!(
            codex_of(
                &line,
                table(),
                env(&["HOME=/h", "CODEX_THREAD_ID=thr-1"]),
                no_session()
            )
            .unwrap(),
            Codex {
                server: Some(pid(50)),
                server_session: None,
                environment_withheld: false
            },
        );
        assert_eq!(
            codex_of(
                &line,
                table(),
                env(&["HOME=/h", "CODEX_HOME=/c"]),
                no_session()
            )
            .unwrap(),
            Codex {
                server: None,
                server_session: None,
                environment_withheld: false
            },
        );
    }

    #[test]
    fn reads_the_caller_s_environment_before_its_arguments_which_an_exit_between_would_empty() {
        let exited = std::cell::Cell::new(false);
        let args = |p: Pid| {
            exited.set(true);
            argv(&[(50, Some(&["bazhen", "devices"])), (1, None)])(p)
        };
        let environ = |_: Pid| {
            Ok(Some(if exited.get() {
                Vec::new()
            } else {
                os(&["CODEX_THREAD_ID=thr-1"])
            }))
        };
        assert_eq!(
            codex_of(&[pid(50), pid(1)], args, environ, no_session())
                .unwrap()
                .server,
            Some(pid(50))
        );
    }

    #[test]
    fn names_the_server_over_the_caller_s_own_environment() {
        let line = [pid(50), pid(40), pid(1)];
        let table = argv(&[(50, Some(&["bazhen"])), (40, Some(SERVER)), (1, None)]);
        let marked = |_: Pid| Ok(Some(os(&["CODEX_THREAD_ID=thr-1"])));
        assert_eq!(
            codex_of(&line, table, marked, no_session()).unwrap().server,
            Some(pid(40))
        );
    }

    #[test]
    fn says_a_withheld_environment_marks_no_caller_and_leaves_the_server_named() {
        let withheld = |_: Pid| Ok(None);
        let alone = argv(&[(50, Some(&["bazhen"])), (1, None)]);
        let served = argv(&[(50, Some(&["bazhen"])), (40, Some(SERVER)), (1, None)]);
        assert_eq!(
            [
                codex_of(&[pid(50), pid(1)], alone, withheld, no_session()).unwrap(),
                codex_of(&[pid(50), pid(40), pid(1)], served, withheld, no_session()).unwrap(),
            ],
            [
                Codex {
                    server: None,
                    server_session: None,
                    environment_withheld: true
                },
                Codex {
                    server: Some(pid(40)),
                    server_session: None,
                    environment_withheld: true
                },
            ],
        );
    }

    /// The reader's uid and gid, apart so that a rule reading one for the other is told apart.
    #[cfg(target_os = "linux")]
    const READER_UID: u32 = 1000;
    #[cfg(target_os = "linux")]
    const READER_GID: u32 = 2000;
    #[cfg(target_os = "linux")]
    const READER: Credentials = Credentials {
        uids: [READER_UID; 4],
        gids: [READER_GID; 4],
    };

    /// A `newgrp libvirt` shell's credentials: every uid the reader's, every gid group 141.
    #[cfg(target_os = "linux")]
    const GROUP_SHELL: Credentials = Credentials {
        uids: [READER_UID; 4],
        gids: [141; 4],
    };

    #[cfg(target_os = "linux")]
    fn group_withheld(owner: u32, theirs: Credentials) -> bool {
        withheld_for_group(owner, theirs, READER)
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[cfg(target_os = "linux")]
    fn takes_a_denial_for_the_group_s_when_every_uid_is_the_reader_s_and_every_gid_one_other() {
        assert!(group_withheld(READER_UID, GROUP_SHELL));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[cfg(target_os = "linux")]
    fn takes_no_denial_for_the_group_s_from_a_process_that_isn_t_dumpable() {
        assert!(!group_withheld(0, GROUP_SHELL));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[cfg(target_os = "linux")]
    fn takes_no_denial_for_the_group_s_when_any_uid_isn_t_the_reader_s() {
        for slot in 0..4 {
            let mut theirs = GROUP_SHELL;
            theirs.uids[slot] = 0;
            assert!(!group_withheld(READER_UID, theirs), "uid {slot}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[cfg(target_os = "linux")]
    fn takes_no_denial_for_the_group_s_when_the_gids_differ_among_themselves() {
        for slot in 0..4 {
            let mut theirs = GROUP_SHELL;
            theirs.gids[slot] = READER_GID;
            assert!(!group_withheld(READER_UID, theirs), "gid {slot}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[cfg(target_os = "linux")]
    fn compares_with_the_reader_s_filesystem_uid_and_gid() {
        let reader = |uid: u32, gid: u32| Credentials {
            uids: [1, 1, 1, uid],
            gids: [1, 1, 1, gid],
        };
        assert_eq!(
            [
                withheld_for_group(READER_UID, GROUP_SHELL, reader(READER_UID, READER_GID)),
                withheld_for_group(READER_UID, GROUP_SHELL, reader(READER_UID, 141)),
                withheld_for_group(READER_UID, GROUP_SHELL, reader(1, READER_GID)),
            ],
            [true, false, false],
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[cfg(target_os = "linux")]
    fn takes_no_denial_for_the_group_s_when_every_gid_is_the_reader_s() {
        let theirs = Credentials {
            gids: [READER_GID; 4],
            ..GROUP_SHELL
        };
        assert!(!group_withheld(READER_UID, theirs));
    }

    #[cfg(target_os = "linux")]
    fn denied(kind: io::ErrorKind) -> io::Result<Vec<OsString>> {
        Err(io::Error::from(kind))
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[cfg(target_os = "linux")]
    fn withholds_only_a_denied_read_that_the_group_explains() {
        let read = [
            withheld_or(denied(io::ErrorKind::PermissionDenied), || Ok(true)),
            withheld_or(Ok(os(&["HOME=/h"])), || Ok(true)),
        ];
        assert_eq!(read.map(Result::unwrap), [None, Some(os(&["HOME=/h"]))]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[cfg(target_os = "linux")]
    fn keeps_a_denial_the_group_doesn_t_explain_and_every_other_error() {
        let kept = [
            withheld_or(denied(io::ErrorKind::PermissionDenied), || Ok(false)),
            withheld_or(denied(io::ErrorKind::PermissionDenied), || {
                Err(io::Error::other("gone"))
            }),
            withheld_or(denied(io::ErrorKind::NotFound), || Ok(true)),
            withheld_or(Err(io::Error::other("ESRCH")), || Ok(true)),
        ];
        assert!(kept.iter().all(Result::is_err), "{kept:?}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn takes_no_denial_of_init_s_or_this_process_s_environment_for_the_group_s() {
        let init = Pid::from_raw(1).unwrap();
        assert_eq!(
            [
                group_withholds(init).unwrap(),
                group_withholds(getpid()).unwrap()
            ],
            [false, false],
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn takes_this_process_for_a_group_shell_to_a_reader_of_another_group() {
        let ours = process::credentials(getpid()).unwrap();
        let [.., gid] = ours.gids;
        let other_group = Credentials {
            gids: [gid.wrapping_add(1); 4],
            ..ours
        };
        let other_user = Credentials {
            uids: ours.uids.map(|uid| uid.wrapping_add(1)),
            ..other_group
        };
        assert_eq!(
            [
                withholds_from(getpid(), other_group).unwrap(),
                withholds_from(getpid(), other_user).unwrap(),
            ],
            [true, false],
        );
    }

    #[test]
    fn reads_this_process_s_own_environment_whole() {
        let path = std::env::var_os("PATH").unwrap();
        let mut entry = OsString::from("PATH=");
        entry.push(path);
        assert!(own_environ(getpid()).unwrap().unwrap().contains(&entry));
    }

    #[test]
    fn refuses_a_caller_whose_environment_it_can_t_read() {
        let table = argv(&[(50, Some(&["bazhen"])), (1, None)]);
        let unreadable = |_: Pid| Err(io::Error::other("gone"));
        let read = codex_of(&[pid(50), pid(1)], table, unreadable, no_session());
        assert!(matches!(read, Err(Refused::Unreadable(_))));
    }

    #[test]
    fn reads_the_session_of_the_app_server_on_the_line_and_of_no_other_process() {
        let asked = RefCell::new(Vec::new());
        let session = |p: Pid| {
            asked.borrow_mut().push(p.as_raw_pid());
            Ok(Some(pid(35)))
        };
        let table = argv(&[(50, Some(&["bazhen"])), (40, Some(SERVER)), (1, None)]);
        let read = codex_of(
            &[pid(50), pid(40), pid(1)],
            table,
            no_environment(),
            session,
        );
        assert_eq!(
            (read.unwrap(), asked.take()),
            (
                Codex {
                    server: Some(pid(40)),
                    server_session: Some(pid(35)),
                    environment_withheld: false
                },
                vec![40]
            )
        );
    }

    #[test]
    fn reads_no_session_for_a_caller_marked_only_by_its_environment() {
        let asked = RefCell::new(Vec::new());
        let session = |p: Pid| {
            asked.borrow_mut().push(p.as_raw_pid());
            Ok(Some(pid(35)))
        };
        let table = argv(&[(50, Some(&["bazhen"])), (1, None)]);
        let marked = |_: Pid| Ok(Some(os(&["CODEX_THREAD_ID=thr-1"])));
        let read = codex_of(&[pid(50), pid(1)], table, marked, session);
        assert_eq!(
            (read.unwrap(), asked.take()),
            (
                Codex {
                    server: Some(pid(50)),
                    server_session: None,
                    environment_withheld: false
                },
                vec![]
            )
        );
    }

    #[test]
    fn refuses_a_line_whose_app_server_s_session_it_can_t_read() {
        let table = argv(&[(50, Some(&["bazhen"])), (40, Some(SERVER)), (1, None)]);
        let gone = |_: Pid| Err(io::Error::other("gone"));
        let read = codex_of(&[pid(50), pid(40), pid(1)], table, no_environment(), gone);
        assert!(matches!(read, Err(Refused::Unreadable(_))), "{read:?}");
    }

    /// A shell run as `codex app-server` starts a child in a session of the child's own, as a
    /// command an agent's terminal started leads one, and the child is read: the server's session
    /// is the test's, not the caller's. Both print their pids, then wait on standard input; the
    /// test closes it, and each exits by itself. Nothing is signalled.
    #[cfg(target_os = "linux")]
    #[test]
    fn reads_the_app_server_s_own_session_not_the_caller_s() {
        use std::io::BufRead as _;
        use std::os::unix::process::CommandExt as _;

        let mut server = std::process::Command::new("/bin/sh")
            .arg0("codex")
            .args([
                "-c",
                r"echo $$; setsid sh -c 'echo $$; read _'; exit $?",
                "app-server",
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = server.stdin.take().unwrap();
        let mut lines = std::io::BufReader::new(server.stdout.take().unwrap()).lines();
        let mut next_pid = || pid(lines.next().unwrap().unwrap().trim().parse().unwrap());
        let (server_pid, caller) = (next_pid(), next_pid());
        let read = of_pid(caller, now());
        drop(stdin);
        server.wait().unwrap();
        let read = read.unwrap();
        assert_eq!(
            (read.session, read.codex_server, read.codex_server_session),
            (
                Some(caller),
                Some(server_pid),
                bazhen_pid::session(None).unwrap()
            )
        );
    }

    /// Pid 30 leads the session, which 40 and 50 are in; 60 is in another, as is 1, another
    /// user's.
    fn sessions() -> impl Fn(Pid) -> io::Result<Option<Pid>> {
        |p| match p.as_raw_pid() {
            30 | 40 | 50 => Ok(Some(pid(30))),
            60 => Ok(Some(pid(60))),
            1 => Ok(Some(pid(1))),
            _ => Err(io::Error::from(io::ErrorKind::NotFound)),
        }
    }

    fn in_session(
        pids: &[i32],
        args: impl Fn(Pid) -> io::Result<Option<Vec<OsString>>>,
    ) -> Result<bool, Refused> {
        let pids = pids.iter().copied().map(pid).collect();
        server_in_session(pid(30), pids, sessions(), args, tcp::gone_from_proc)
    }

    #[test]
    fn finds_a_codex_app_server_among_the_sessions_processes_and_only_there() {
        let shells = argv(&[(30, Some(&["claude"])), (50, Some(&["sh"])), (1, None)]);
        let served = argv(&[(30, Some(&["claude"])), (40, Some(SERVER)), (1, None)]);
        let elsewhere = argv(&[(30, Some(&["claude"])), (60, Some(SERVER)), (1, None)]);
        assert_eq!(
            [
                in_session(&[1, 30, 50], shells).unwrap(),
                in_session(&[1, 30, 40], served).unwrap(),
                in_session(&[1, 30, 60], elsewhere).unwrap(),
            ],
            [false, true, false]
        );
    }

    #[test]
    fn skips_a_process_gone_or_exited_while_the_session_was_read() {
        let exited = argv(&[(30, Some(&["claude"])), (40, Some(&[])), (1, None)]);
        assert!(!in_session(&[1, 30, 40, 99], exited).unwrap());
    }

    #[test]
    fn refuses_a_session_whose_processes_it_can_t_read() {
        let unreadable = |p: Pid| match p.as_raw_pid() {
            40 => Err(io::Error::from(io::ErrorKind::PermissionDenied)),
            _ => Ok(Some(os(&["sh"]))),
        };
        let read = in_session(&[30, 40], unreadable);
        assert!(matches!(read, Err(Refused::Unreadable(_))), "{read:?}");
    }

    /// `program`, as `setsid` starts it in a session of its own, waiting on its standard input,
    /// and whether `codex_server_in` finds an app-server in that session. The test then closes its
    /// input, so it exits by itself; nothing is signalled.
    #[cfg(target_os = "linux")]
    fn served_in_own_session(program: &Path) -> bool {
        use std::io::BufRead as _;

        let mut leader = std::process::Command::new("setsid")
            .arg(program)
            .args(["-c", r"echo $$; read _; exit $?", "app-server"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = leader.stdin.take().unwrap();
        let mut lines = std::io::BufReader::new(leader.stdout.take().unwrap()).lines();
        let at = pid(lines.next().unwrap().unwrap().trim().parse().unwrap());
        let found = codex_server_in(at);
        drop(stdin);
        leader.wait().unwrap();
        found.unwrap()
    }

    /// A shell named `codex`, by a link, run with `app-server` among its arguments, leads a session
    /// that holds an app-server; the shell by its own name leads one that doesn't.
    #[cfg(target_os = "linux")]
    #[test]
    fn finds_a_live_codex_app_server_in_its_session_and_none_in_a_shells() {
        let dir = std::env::temp_dir().join(format!("bz-peer-session-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let codex = dir.join("codex");
        std::os::unix::fs::symlink("/bin/sh", &codex).unwrap();
        let found = [
            served_in_own_session(&codex),
            served_in_own_session(Path::new("/bin/sh")),
        ];
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, [true, false]);
    }

    #[test]
    fn refuses_a_line_through_a_process_of_this_user_it_can_t_read() {
        let table = argv(&[(50, Some(&["bazhen", "devices"])), (1, None)]);
        let read = codex_server(&[pid(50), pid(40), pid(1)], table);
        assert!(matches!(read, Err(Refused::Unreadable(_))));
    }

    #[test]
    fn reads_this_process_s_own_arguments_as_its_user_s() {
        let ours: Vec<OsString> = std::env::args_os().collect();
        assert_eq!(own_args(getpid()).unwrap(), Some(ours));
    }

    const NO_CODEX: Codex = Codex {
        server: None,
        server_session: None,
        environment_withheld: false,
    };

    /// Arguments that read as a shell's for every pid but `pid`'s, which `then` answers, and
    /// init's, another user's.
    fn shells_but(
        pid: i32,
        then: impl Fn() -> io::Result<Option<Vec<OsString>>>,
    ) -> impl Fn(Pid) -> io::Result<Option<Vec<OsString>>> {
        move |p| match p.as_raw_pid() {
            1 => Ok(None),
            raw if raw == pid => then(),
            _ => Ok(Some(os(&["sh"]))),
        }
    }

    fn no_environment() -> impl Fn(Pid) -> io::Result<Option<Vec<OsString>>> {
        |_| Ok(Some(Vec::new()))
    }

    /// A session reader for lines whose app-server's session no test reads: each process leads
    /// one led from outside the namespace.
    fn no_session() -> impl Fn(Pid) -> io::Result<Option<Pid>> {
        |_| Ok(None)
    }

    /// A step to `parent`, of a process that started at `started`.
    fn to(parent: i32, started: u64) -> Step {
        Step {
            parent: Pid::from_raw(parent),
            started,
            name: "sh".to_owned(),
        }
    }

    /// Each pause `line_of` asks for, which a test takes note of rather than waits out.
    fn pauses() -> (Rc<RefCell<Vec<Duration>>>, impl Fn(Duration)) {
        let taken = Rc::new(RefCell::new(Vec::new()));
        let noted = Rc::clone(&taken);
        (taken, move |pause| noted.borrow_mut().push(pause))
    }

    fn ms(each: &[u64]) -> Vec<Duration> {
        each.iter().copied().map(Duration::from_millis).collect()
    }

    #[test]
    fn reads_again_a_line_an_ancestor_left_while_its_arguments_were_read_and_answers_the_line_left()
    {
        let exited = Cell::new(false);
        let step = |p: Pid| match p.as_raw_pid() {
            50 if exited.get() => Ok(to(1, 5)),
            50 => Ok(to(40, 5)),
            40 if exited.get() => Err(io::Error::other("process 40 has exited")),
            40 => Ok(to(30, 4)),
            30 => Ok(to(1, 3)),
            _ => Ok(to(0, 0)),
        };
        let args = shells_but(40, || {
            exited.set(true);
            Ok(Some(Vec::new()))
        });
        let (taken, pause) = pauses();
        let answer = line_of(pid(50), step, args, no_environment(), no_session(), pause).unwrap();
        assert_eq!(answer, (vec![pid(1)], vec![String::new()], NO_CODEX));
        assert_eq!(*taken.borrow(), ms(&[1]));
    }

    #[test]
    fn waits_out_an_ancestor_that_shows_no_arguments_while_it_exits_until_it_hands_the_caller_on() {
        let reads = Cell::new(0);
        let handed_on = || reads.get() >= 5;
        let step = |p: Pid| match p.as_raw_pid() {
            50 if handed_on() => Ok(to(1, 5)),
            50 => Ok(to(40, 5)),
            40 => Ok(to(1, 4)),
            _ => Ok(to(0, 0)),
        };
        let args = shells_but(40, || {
            reads.set(reads.get() + 1);
            Ok(Some(Vec::new()))
        });
        let (taken, pause) = pauses();
        let answer = line_of(pid(50), step, args, no_environment(), no_session(), pause).unwrap();
        assert_eq!(answer, (vec![pid(1)], vec![String::new()], NO_CODEX));
        assert_eq!(*taken.borrow(), ms(&[1, 2, 4, 8, 16]));
    }

    #[test]
    fn refuses_a_line_that_changes_each_time_it_is_read_after_tries_that_wait_127_ms_in_all() {
        let walks = Cell::new(0);
        let step = |p: Pid| match p.as_raw_pid() {
            50 => {
                walks.set(walks.get() + 1);
                Ok(to(if walks.get() % 2 == 1 { 40 } else { 41 }, 5))
            }
            40 | 41 => Ok(to(1, 4)),
            _ => Ok(to(0, 0)),
        };
        let (taken, pause) = pauses();
        let refused = line_of(
            pid(50),
            step,
            shells_but(0, || Ok(None)),
            no_environment(),
            no_session(),
            pause,
        );
        assert_eq!(
            refused.map_err(|refused| refused.to_string()),
            Err("a process on the caller's line can't be read: \
                 the caller's line changed while it was read"
                .to_owned())
        );
        assert_eq!(walks.get(), 2 * LINE_TRIES);
        assert_eq!(*taken.borrow(), ms(&[1, 2, 4, 8, 16, 32, 64]));
    }

    #[test]
    fn answers_no_line_pieced_from_an_ancestor_and_the_process_that_took_its_pid() {
        let walks = Cell::new(0);
        let step = |p: Pid| match p.as_raw_pid() {
            50 => {
                walks.set(walks.get() + 1);
                Ok(to(if walks.get() == 1 { 40 } else { 1 }, 5))
            }
            40 => Ok(to(99, 7)),
            99 => Ok(to(1, 6)),
            _ => Ok(to(0, 0)),
        };
        let args = |p: Pid| match p.as_raw_pid() {
            1 => Ok(None),
            99 => Ok(Some(os(SERVER))),
            _ => Ok(Some(os(&["sh"]))),
        };
        let answer = line_of(pid(50), step, args, no_environment(), no_session(), |_| {}).unwrap();
        assert_eq!(answer, (vec![pid(1)], vec![String::new()], NO_CODEX));
    }

    #[test]
    fn answers_no_line_through_a_pid_another_process_took_in_place_between_the_walks() {
        let walks = Cell::new(0);
        let step = |p: Pid| match p.as_raw_pid() {
            50 => Ok(to(40, 5)),
            40 => {
                walks.set(walks.get() + 1);
                Ok(to(1, if walks.get() == 1 { 3 } else { 4 }))
            }
            _ => Ok(to(0, 0)),
        };
        let args = |p: Pid| match p.as_raw_pid() {
            1 => Ok(None),
            40 if walks.get() == 1 => Ok(Some(os(SERVER))),
            _ => Ok(Some(os(&["sh"]))),
        };
        let answer = line_of(pid(50), step, args, no_environment(), no_session(), |_| {}).unwrap();
        assert_eq!(
            answer,
            (vec![pid(40), pid(1)], strings(&["sh", ""]), NO_CODEX)
        );
    }

    #[test]
    fn names_each_ancestor_as_the_walk_answered_read_it() {
        let step_of = |parent: i32, started: u64, name: &str| Step {
            name: name.to_owned(),
            ..to(parent, started)
        };
        let step = |p: Pid| match p.as_raw_pid() {
            50 => Ok(step_of(40, 5, "bazhen-hook")),
            40 => Ok(step_of(30, 4, "claude")),
            30 => Ok(step_of(1, 3, "-fish")),
            _ => Ok(to(0, 0)),
        };
        let (ancestors, names, _) = line_of(
            pid(50),
            step,
            shells_but(0, || Ok(None)),
            no_environment(),
            no_session(),
            |_| {},
        )
        .unwrap();
        assert_eq!(
            (ancestors, names),
            (
                vec![pid(40), pid(30), pid(1)],
                strings(&["claude", "-fish", ""])
            )
        );
    }

    /// The processes above a live subreaper that isn't init, pid 700, by pid: each one's parent,
    /// name and arguments. The root `sshd` is another user's.
    const SUBREAPED: [(i32, i32, &str, Option<&[&str]>); 5] = [
        (
            700,
            690,
            "bazhen-capped",
            Some(&["bazhen-capped", "--", "cargo"]),
        ),
        (690, 680, "cargo", Some(&["cargo", "nextest", "run"])),
        (680, 670, "zsh", Some(&["-zsh"])),
        (670, 660, "sshd", Some(&["sshd: dev@pts/0"])),
        (660, 1, "sshd", None),
    ];

    /// An orphan, pid 950, as `line_of` reads it handed to `parent`, its environment naming a
    /// Codex thread when `marked`.
    fn orphan_handed_to(parent: i32, marked: bool) -> (Vec<Pid>, Vec<String>, Codex) {
        let step = |p: Pid| match p.as_raw_pid() {
            950 => Ok(Step {
                parent: Pid::from_raw(parent),
                started: 9,
                name: "bazhen".to_owned(),
            }),
            raw => SUBREAPED
                .iter()
                .find(|(at, ..)| *at == raw)
                .map(|(_, up, name, _)| Step {
                    parent: Pid::from_raw(*up),
                    started: 7,
                    name: (*name).to_owned(),
                })
                .ok_or_else(|| io::Error::other("gone")),
        };
        let mut table: Vec<(i32, Option<&[&str]>)> = SUBREAPED
            .iter()
            .map(|(at, _, _, args)| (*at, *args))
            .collect();
        table.extend([(950, Some(&["bazhen", "devices"][..])), (1, None)]);
        let environ = |p: Pid| {
            let vars: &[&str] = if marked && p == pid(950) {
                &["CODEX_THREAD_ID=thr-1"]
            } else {
                &[]
            };
            Ok(Some(os(vars)))
        };
        line_of(pid(950), step, argv(&table), environ, no_session(), |_| {}).unwrap()
    }

    #[test]
    fn reads_an_orphan_handed_to_a_subreaper_as_one_handed_to_init_but_for_the_processes_between() {
        for marked in [false, true] {
            let codex = Codex {
                server: marked.then(|| pid(950)),
                server_session: None,
                environment_withheld: false,
            };
            assert_eq!(
                [orphan_handed_to(1, marked), orphan_handed_to(700, marked)],
                [
                    (vec![pid(1)], strings(&[""]), codex),
                    (
                        [700, 690, 680, 670, 660, 1].map(pid).to_vec(),
                        strings(&["bazhen-capped", "cargo", "zsh", "sshd", "sshd", ""]),
                        codex
                    ),
                ],
                "marked: {marked}"
            );
        }
    }

    #[test]
    fn reads_again_a_line_whose_ancestor_was_renamed_between_the_walks() {
        let walks = Cell::new(0);
        let step = |p: Pid| match p.as_raw_pid() {
            50 => Ok(to(40, 5)),
            40 => {
                walks.set(walks.get() + 1);
                let name = if walks.get() == 1 { "sh" } else { "claude" };
                Ok(Step {
                    name: name.to_owned(),
                    ..to(1, 4)
                })
            }
            _ => Ok(to(0, 0)),
        };
        let (taken, pause) = pauses();
        let answer = line_of(
            pid(50),
            step,
            shells_but(0, || Ok(None)),
            no_environment(),
            no_session(),
            pause,
        )
        .unwrap();
        assert_eq!(
            (answer, taken.borrow().clone()),
            (
                (vec![pid(40), pid(1)], strings(&["claude", ""]), NO_CODEX),
                ms(&[1])
            )
        );
    }

    #[test]
    fn reads_this_process_s_own_name_as_ps_shows_it() {
        let comm = process::comm(getpid()).unwrap();
        assert_eq!(step(getpid()).unwrap().name, comm.to_string_lossy());
    }

    #[test]
    fn refuses_a_caller_whose_pid_another_process_took_while_its_line_was_read() {
        let walks = Cell::new(0);
        let step = |p: Pid| match p.as_raw_pid() {
            50 => {
                walks.set(walks.get() + 1);
                Ok(to(1, if walks.get() == 1 { 5 } else { 6 }))
            }
            _ => Ok(to(0, 0)),
        };
        let refused = line_of(
            pid(50),
            step,
            shells_but(0, || Ok(None)),
            no_environment(),
            no_session(),
            |_| {},
        );
        assert_eq!(
            refused.map_err(|refused| refused.to_string()),
            Err("a process on the caller's line can't be read: \
                 the caller's pid was taken by another process while its line was read"
                .to_owned())
        );
    }

    #[test]
    fn refuses_a_caller_whose_pid_another_process_took_after_a_try_that_failed() {
        let walks = Cell::new(0);
        let step = |p: Pid| match p.as_raw_pid() {
            50 => {
                walks.set(walks.get() + 1);
                Ok(if walks.get() == 1 {
                    to(40, 5)
                } else {
                    to(1, 6)
                })
            }
            40 => Ok(to(1, 4)),
            _ => Ok(to(0, 0)),
        };
        let args = shells_but(40, || Err(io::Error::other("gone")));
        let refused = line_of(pid(50), step, args, no_environment(), no_session(), |_| {});
        assert_eq!(
            refused.map_err(|refused| refused.to_string()),
            Err("a process on the caller's line can't be read: \
                 the caller's pid was taken by another process while its line was read"
                .to_owned())
        );
    }

    #[test]
    fn refuses_at_once_a_caller_it_can_t_read_never_answering_the_process_that_takes_its_pid() {
        let caller_reads = Cell::new(0);
        let step = |p: Pid| match p.as_raw_pid() {
            50 => {
                caller_reads.set(caller_reads.get() + 1);
                if caller_reads.get() == 1 {
                    Err(io::Error::other("process Pid(50) has exited"))
                } else {
                    Ok(to(40, 6))
                }
            }
            40 => Ok(to(1, 4)),
            _ => Ok(to(0, 0)),
        };
        let args = |p: Pid| match p.as_raw_pid() {
            1 => Ok(None),
            40 => Ok(Some(os(SERVER))),
            _ => Ok(Some(os(&["sh"]))),
        };
        let (taken, pause) = pauses();
        let refused = line_of(pid(50), step, args, no_environment(), no_session(), pause);
        assert_eq!(
            refused.as_ref().map_err(ToString::to_string),
            Err("a process on the caller's line can't be read: \
                 the caller can't be read (it may have exited): process Pid(50) has exited"
                .to_owned())
        );
        assert!(matches!(refused, Err(Refused::Unreadable(_))));
        assert_eq!(*taken.borrow(), ms(&[]));
        assert_eq!(caller_reads.get(), 1);
    }

    #[test]
    fn reads_again_a_line_through_an_ancestor_it_can_t_read_as_it_exits_and_answers_the_line_left()
    {
        let handed_on = Cell::new(false);
        let step = |p: Pid| match p.as_raw_pid() {
            50 if handed_on.get() => Ok(to(1, 5)),
            50 => Ok(to(40, 5)),
            40 => {
                handed_on.set(true);
                Err(io::Error::other("process Pid(40) has exited"))
            }
            _ => Ok(to(0, 0)),
        };
        let (taken, pause) = pauses();
        let answer = line_of(
            pid(50),
            step,
            shells_but(0, || Ok(None)),
            no_environment(),
            no_session(),
            pause,
        );
        assert_eq!(
            answer.map_err(|refused| refused.to_string()),
            Ok((vec![pid(1)], vec![String::new()], NO_CODEX))
        );
        assert_eq!(*taken.borrow(), ms(&[1]));
    }

    #[test]
    fn refuses_with_no_pause_a_caller_that_goes_between_the_walks_of_a_try() {
        let caller_reads = Cell::new(0);
        let step = |p: Pid| match p.as_raw_pid() {
            50 => {
                caller_reads.set(caller_reads.get() + 1);
                if caller_reads.get() == 1 {
                    Ok(to(40, 5))
                } else {
                    Err(io::Error::other("process Pid(50) has exited"))
                }
            }
            40 => Ok(to(1, 4)),
            _ => Ok(to(0, 0)),
        };
        let (taken, pause) = pauses();
        let refused = line_of(
            pid(50),
            step,
            shells_but(0, || Ok(None)),
            no_environment(),
            no_session(),
            pause,
        );
        assert_eq!(*taken.borrow(), ms(&[]));
        assert_eq!(caller_reads.get(), 2);
        assert_eq!(
            refused.as_ref().map_err(ToString::to_string),
            Err("a process on the caller's line can't be read: \
                 the caller can't be read (it may have exited): process Pid(50) has exited"
                .to_owned())
        );
        assert!(matches!(refused, Err(Refused::Unreadable(_))));
    }

    #[test]
    fn refuses_a_line_that_holds_still_through_a_process_that_shows_no_arguments() {
        let step = |p: Pid| match p.as_raw_pid() {
            50 => Ok(to(40, 5)),
            40 => Ok(to(1, 4)),
            _ => Ok(to(0, 0)),
        };
        let refused = line_of(
            pid(50),
            step,
            shells_but(40, || Ok(Some(Vec::new()))),
            no_environment(),
            no_session(),
            |_| {},
        );
        assert_eq!(
            refused.map_err(|refused| refused.to_string()),
            Err("a process on the caller's line can't be read: \
                 process Pid(40) shows no arguments"
                .to_owned())
        );
    }
}
