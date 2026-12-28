//! Who is at the other end of a connection, read in-process: a Unix socket's peer by
//! `bazhen_peer::of`, a loopback TCP caller as the processes holding its socket
//! (`bazhen_peer::tcp`); and whose process that is among the terminals the daemon runs.

use std::collections::{HashMap, HashSet};
use std::io;
use std::net::SocketAddr;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bazhen_peer::tcp::{self, Candidate, ProcView, Scan, Wanted};
use bazhen_peer::{Connector, Peer, Refused};
use bazhen_protocol::daemon::HttpCallers;
use bazhen_protocol::ids::AgentId;
use bazhen_store::LiveTerminal;
use rustix::process::Pid;
use serde_json::Value;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use tokio_util::task::TaskTracker;

use crate::config::js;

/// How long one reading may take: the peer is waiting on its own reply meanwhile.
pub(crate) const READ: Duration = Duration::from_secs(2);

/// The pause before a TCP caller is read again, doubled after each up to `LAST_AGAIN`.
const FIRST_AGAIN: Duration = Duration::from_millis(10);
const LAST_AGAIN: Duration = Duration::from_millis(160);

/// The most readings at once; more wait their turn.
pub(crate) const MAX_READING: usize = 8;

/// Why a caller is told to try again where the kernel names a socket's last user, and its
/// connection waited in the backlog while the daemon was at its connection cap.
pub(crate) const BACKLOGGED: &str = "the connection waited in the backlog while the daemon was at \
     its connection cap, so the process that connected can't be told from one it handed it to";

const _: () = assert!(
    cfg!(any(target_os = "linux", target_os = "macos")),
    "a loopback HTTP caller is found only through Linux's /proc or macOS's libproc"
);

/// Whether `peers` tell which process calls over loopback HTTP, as the daemon checks once it starts:
/// a call of its own, to a listener of its own, must read as its process alone. Where `/proc` is
/// hidden, the daemon runs outside its callers' PID namespace, or libproc describes a socket in a
/// layout it doesn't read, it doesn't, and every HTTP caller will be refused.
pub(crate) async fn calling_itself(peers: &Peers) -> HttpCallers {
    let called = async {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let caller = tokio::net::TcpStream::connect(listener.local_addr()?).await?;
        let (accepted, _) = listener.accept().await?;
        Ok::<_, io::Error>((caller, accepted))
    };
    match called.await {
        Ok((_caller, accepted)) => {
            let socket = PeerSocket::tcp_accepted_now(
                accepted.as_fd(),
                accepted.peer_addr(),
                accepted.local_addr(),
            );
            found_itself(peers.read(&socket).await, std::process::id())
        }
        Err(err) => HttpCallers::Unidentified {
            why: format!("it can't call itself over loopback: {err}"),
        },
    }
}

/// What a call of the daemon's own, `read`, says of how it reads HTTP callers: only `itself`
/// may hold the call's socket.
fn found_itself(read: PeerRead, itself: u32) -> HttpCallers {
    let why = match read {
        PeerRead::Held(holders)
            if holders
                .iter()
                .map(|holder| u32::try_from(holder.pid.as_raw_pid()).ok())
                .eq([Some(itself)]) =>
        {
            return HttpCallers::Identified;
        }
        PeerRead::Held(holders) => {
            let pids = holders
                .iter()
                .map(|holder| holder.pid.as_raw_pid().to_string())
                .collect::<Vec<_>>();
            format!(
                "calling itself, pid {itself}, it found its socket held by {}",
                if pids.is_empty() {
                    "none".to_owned()
                } else {
                    pids.join(", ")
                }
            )
        }
        PeerRead::Unread(why) | PeerRead::Retry(why) => why,
        PeerRead::Unheld(_) => "no process holding its own call's socket can be read".to_owned(),
        PeerRead::Late => "its own call wasn't read in time".to_owned(),
        PeerRead::Read(_) => "its own call read as a Unix socket's".to_owned(),
    };
    HttpCallers::Unidentified { why }
}

/// A connection, as every request on it carries it: its end of a Unix socket, a dup of its
/// descriptor or why there is none, or a loopback TCP connection's two addresses; and the epoch
/// microsecond it was accepted by, which its peer's process must have started by.
#[derive(Debug, Clone)]
pub(crate) struct PeerSocket {
    end: End,
    accepted: u64,
    /// The process the kernel named as a Unix socket's peer as it was accepted, for the log alone:
    /// it is named even where the peer can't be read.
    named: Option<Pid>,
}

/// When a Unix socket's connection was accepted, in epoch microseconds, and, where the kernel's
/// name for its peer can be a process other than the one that connected
/// (`bazhen_peer::PINS_CONNECTOR`), the process it named then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Accepted {
    pub(crate) at: u64,
    pub(crate) connector: Option<Connector>,
}

#[derive(Debug, Clone)]
enum End {
    Unix(Arc<OwnedFd>, Option<Connector>),
    /// `daemon`, the id of the daemon's own end as it was read at accept, where the pass finds
    /// the caller's end (`tcp::accepted_end`).
    Tcp {
        client: SocketAddr,
        server: SocketAddr,
        daemon: Option<u64>,
    },
    Unreadable(String),
    /// Not read for what may not hold if the caller connects again, as a connector pinned too
    /// late on a busy host, or a connection that waited at the cap: told to try again.
    Retry(String),
}

/// Now, as the epoch microsecond a connection accepted now was accepted by.
fn accepted_now() -> u64 {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    u64::try_from(ns.div_ceil(1000)).unwrap_or(u64::MAX)
}

impl PeerSocket {
    /// The process the kernel named at accept, for the log alone: never who the caller is.
    pub(crate) fn named(&self) -> Option<Pid> {
        self.named
    }

    /// `socket`, accepted now, before any request on it is read: where the kernel's name for its
    /// peer can be another process than the one that connected, the one it names now is pinned,
    /// and each request read as that one, or refused when it can't be read now.
    pub(crate) fn accepted_now(socket: BorrowedFd<'_>) -> Self {
        Self::accepted_at(socket, accepted_now())
    }

    /// `socket`, accepted at `accepted` (epoch microseconds), as `accepted_now`.
    fn accepted_at(socket: BorrowedFd<'_>, accepted: u64) -> Self {
        let connector = if bazhen_peer::PINS_CONNECTOR {
            bazhen_peer::connector(socket, accepted).map(Some)
        } else {
            Ok(None)
        };
        Self {
            end: match (socket.try_clone_to_owned(), connector) {
                (Ok(fd), Ok(connector)) => End::Unix(Arc::new(fd), connector),
                (Err(err), _) => End::Unreadable(Refused::Unreadable(err).to_string()),
                (_, Err(refused)) if refused.is_race() => End::Retry(refused.to_string()),
                (_, Err(refused)) => End::Unreadable(refused.to_string()),
            },
            accepted,
            named: bazhen_pid::peer_pid(socket).ok(),
        }
    }

    /// `socket`, accepted now from the listener's backlog after it may have waited there as long
    /// as the daemon was at its connection cap: a process it was handed to meanwhile may have
    /// touched it, so where the kernel names the socket's last user its connector can't be
    /// pinned, and every request on it is told to try again, on a connection of its own.
    pub(crate) fn backlogged_now(socket: BorrowedFd<'_>) -> Self {
        if !bazhen_peer::PINS_CONNECTOR {
            return Self::accepted_now(socket);
        }
        Self {
            end: End::Retry(BACKLOGGED.to_owned()),
            accepted: accepted_now(),
            named: bazhen_pid::peer_pid(socket).ok(),
        }
    }

    /// A TCP connection the daemon accepted now as `socket`, from `client` to its `server` as
    /// each end's address was read.
    pub(crate) fn tcp_accepted_now(
        socket: BorrowedFd<'_>,
        client: io::Result<SocketAddr>,
        server: io::Result<SocketAddr>,
    ) -> Self {
        Self::tcp(client, server, tcp::accepted_end(socket))
    }

    /// A TCP connection, accepted now, from `client` to `server`, the daemon's end of it `daemon`.
    pub(crate) fn tcp(
        client: io::Result<SocketAddr>,
        server: io::Result<SocketAddr>,
        daemon: Result<Option<u64>, Refused>,
    ) -> Self {
        Self {
            end: match (client, server, daemon) {
                (Ok(client), Ok(server), Ok(daemon)) => End::Tcp {
                    client,
                    server,
                    daemon,
                },
                (Err(err), _, _) | (_, Err(err), _) => {
                    End::Unreadable(Refused::Unreadable(err).to_string())
                }
                (_, _, Err(refused)) => End::Unreadable(refused.to_string()),
            },
            accepted: accepted_now(),
            named: None,
        }
    }
}

/// A reading of a connection's peer: who it is, or each process holding a TCP caller's socket;
/// where no process holding it can be read, each one that may hold it unseen; nobody, and why; or
/// late, when the reading was still running at its deadline, which says nothing of the caller but
/// that it wasn't read in time; or to be tried again, when what was read of the caller, or of the
/// processes that may be it, changed meanwhile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PeerRead {
    Read(Peer),
    Held(Vec<Peer>),
    Unheld(Vec<Peer>),
    Unread(String),
    Late,
    Retry(String),
}

/// What a TCP caller's socket was found held by: processes that can be read, or, where none can,
/// each process that may hold it unseen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Found {
    Held(Vec<Peer>),
    Unheld(Vec<Peer>),
}

/// Why a TCP caller wasn't read, and whether it may be read again for the same request: only where
/// no process holding its socket could be read, and those that may hold it unseen changed.
struct Missed {
    why: Refused,
    again: bool,
}

impl From<Refused> for Missed {
    fn from(why: Refused) -> Self {
        Self { why, again: false }
    }
}

impl Missed {
    fn unseen(why: Refused) -> Self {
        let again = why.is_race();
        Self { why, again }
    }
}

/// What the readings of one request keep from one to the next, only ever to refuse it by.
#[derive(Default)]
struct Tries {
    /// The caller's socket, as the tables first named it: another there later is another
    /// connection's.
    end: Option<u64>,
    /// Each process read that might hold the socket unseen. One that has gone since may have sent
    /// the request, so the caller is judged by them all.
    seen: Vec<Peer>,
}

impl Tries {
    fn saw(&mut self, peers: Vec<Peer>) {
        for peer in peers {
            if !self.seen.contains(&peer) {
                self.seen.push(peer);
            }
        }
    }
}

/// The processes that may hold a caller's socket unseen, each one that could be read, and the first
/// race met reading them.
#[derive(Default)]
struct Looked {
    peers: Vec<Peer>,
    race: Option<Refused>,
}

impl Looked {
    /// `candidates` as `read` reads them, every one though one raced.
    ///
    /// # Errors
    ///
    /// The refusal of one that can't be read for sure.
    fn at(candidates: &[Candidate], read: &CandidateFn) -> Result<Self, Refused> {
        let mut looked = Self::default();
        for candidate in candidates {
            match read(*candidate) {
                Ok(peer) => looked.peers.push(peer),
                Err(why) if why.is_race() => {
                    looked.race.get_or_insert(why);
                }
                Err(why) => return Err(why),
            }
        }
        Ok(looked)
    }

    /// Keeps what was read in `tries`, and says whether it raced.
    fn kept(self, tries: &mut Tries) -> Result<(), Missed> {
        tries.saw(self.peers);
        self.race.map_or(Ok(()), |why| Err(Missed::unseen(why)))
    }
}

type ReadFn = dyn Fn(BorrowedFd<'_>, Accepted) -> Result<Peer, Refused> + Send + Sync;
type HolderFn = dyn Fn(Pid, u64) -> Result<Peer, Refused> + Send + Sync;
type CandidateFn = dyn Fn(Candidate) -> Result<Peer, Refused> + Send + Sync;
type View = dyn ProcView + Send + Sync;

/// Reads loopback TCP callers: each one's socket from the connection tables, then the processes
/// holding it, found by one pass over `/proc` for every caller waiting when the pass starts, so
/// callers that arrive together cost one pass rather than one each; then each holder, as a Unix
/// socket's peer is read. Where there are no tables, as on macOS, the pass finds each caller's
/// socket itself, by its pair, beside the daemon's own end of it. Where no holder can be read, each process that may hold the socket
/// unseen is read instead, pinned to its start, and the socket is looked for again after.
pub(crate) struct Tcp {
    view: Arc<View>,
    read: Arc<HolderFn>,
    candidate: Option<Arc<CandidateFn>>,
    uid: u32,
    pass: Mutex<Pass>,
    passes: TaskTracker,
}

/// The callers waiting on the next pass: their sockets, and where to answer each.
#[derive(Default)]
struct Pass {
    wanted: Wanted,
    waiting: Vec<oneshot::Sender<Arc<Result<Scan, String>>>>,
    running: bool,
}

impl Tcp {
    /// Callers read through `view`, each holder as `read` reads it; and where none can be read,
    /// each process that may hold the socket unseen as `candidate` reads it, or, with none, the
    /// caller is refused.
    pub(crate) fn new(
        view: Arc<View>,
        uid: u32,
        read: impl Fn(Pid, u64) -> Result<Peer, Refused> + Send + Sync + 'static,
        candidate: Option<Arc<CandidateFn>>,
    ) -> Self {
        Self {
            view,
            read: Arc::new(read),
            candidate,
            uid,
            pass: Mutex::new(Pass::default()),
            passes: TaskTracker::new(),
        }
    }

    /// The processes holding the socket of the caller connected from `client` to `server`, each
    /// read as one that started by `accepted`; or, where none can be read, each that may hold it
    /// unseen, once the socket and those processes are found the same after they were read. Where
    /// the view lists no tables, the pass finds the caller's end by its pair, beside `daemon`, the
    /// daemon's own end of it. Each read of the processes holds `turn` until it ends, even once
    /// this is given up on. `tries` holds what the earlier readings of the request kept.
    async fn read(
        self: Arc<Self>,
        client: SocketAddr,
        server: SocketAddr,
        daemon: Option<u64>,
        accepted: u64,
        tries: &mut Tries,
        turn: Arc<OwnedSemaphorePermit>,
    ) -> Result<Found, Missed> {
        let (view, uid) = (Arc::clone(&self.view), self.uid);
        let tabled = blocking(&turn, move || tcp::end(&*view, client, server, uid)).await?;
        if tries.end.is_some() && tries.end != tabled {
            return Err(another_socket().into());
        }
        tries.end = tabled;
        let scanned = self.scanned(Want::of(tabled, client, server)).await;
        let (view, read) = (Arc::clone(&self.view), Arc::clone(&self.read));
        let candidate = self.candidate.clone();
        let found = blocking(&turn, move || {
            let scan = scan_of(&scanned)?;
            let inode = match (tabled, daemon) {
                (Some(inode), _) => inode,
                (None, Some(daemon)) => tcp::end_in(scan, client, server, daemon)?,
                (None, None) => {
                    return Err(Missed::from(Refused::Unreadable(io::Error::other(
                        "the daemon's end of the connection wasn't read as it was accepted",
                    ))));
                }
            };
            match tcp::holders(scan, inode) {
                Err(Refused::NoReadableHolder { unreadable }) if unreadable > 0 => {
                    let Some(candidate) = candidate else {
                        return Err(Refused::NoReadableHolder { unreadable }.into());
                    };
                    let candidates = tcp::candidates_found(scan).to_vec();
                    let mut looked = Looked::at(&candidates, &*candidate)?;
                    if let Err(raced) = tcp::candidates(scan) {
                        looked.race = Some(raced);
                    }
                    Ok((inode, Err((candidates, looked))))
                }
                holders => Ok((
                    inode,
                    Ok(tcp::peers(&*view, inode, &holders?, |pid| {
                        read(pid, accepted)
                    })?),
                )),
            }
        })
        .await?;
        let (inode, (candidates, looked)) = match found {
            (_, Ok(held)) => return Ok(Found::Held(held)),
            (inode, Err(unheld)) => (inode, unheld),
        };
        looked.kept(tries)?;
        self.unchanged(client, server, inode, candidates, tries, &turn)
            .await?;
        Ok(Found::Unheld(std::mem::take(&mut tries.seen)))
    }

    /// Whether, once the processes that may hold `inode` unseen were read, the caller's socket is
    /// still `inode`, before a second pass and after it, and that pass finds no process holding it
    /// that can be read, and those processes still `candidates`, each by its start: else one
    /// changed while they were read, which another reading may read for sure. One that only the
    /// second pass finds is read too, and kept in `tries`.
    async fn unchanged(
        self: &Arc<Self>,
        client: SocketAddr,
        server: SocketAddr,
        inode: u64,
        mut candidates: Vec<Candidate>,
        tries: &mut Tries,
        turn: &Arc<OwnedSemaphorePermit>,
    ) -> Result<(), Missed> {
        self.still(client, server, inode, turn).await?;
        let rescanned = self.scanned(Want::Inode(inode)).await;
        let candidate = self.candidate.clone();
        let looked = blocking(turn, move || {
            let scan = scan_of(&rescanned)?;
            let unheld = matches!(
                tcp::holders(scan, inode),
                Err(Refused::NoReadableHolder { .. })
            );
            let key = |c: &Candidate| (c.pid.as_raw_pid(), c.started);
            let changed = Refused::Changed(
                "the processes that may hold the caller's socket changed while they were read",
            );
            if !unheld {
                return Err(Missed::from(changed));
            }
            let mut now = tcp::candidates_found(scan).to_vec();
            let new: Vec<_> = now
                .iter()
                .filter(|c| !candidates.contains(c))
                .copied()
                .collect();
            let mut looked = candidate.map_or_else(
                || Ok(Looked::default()),
                |candidate| Looked::at(&new, &*candidate),
            )?;
            now.sort_by_key(key);
            candidates.sort_by_key(key);
            if let Err(raced) = tcp::candidates(scan) {
                looked.race = Some(raced);
            } else if now != candidates {
                looked.race = Some(changed);
            }
            Ok(looked)
        })
        .await?;
        looked.kept(tries)?;
        Ok(self.still(client, server, inode, turn).await?)
    }

    /// Whether the caller's end of the connection from `client` to `server` is still `inode`.
    async fn still(
        &self,
        client: SocketAddr,
        server: SocketAddr,
        inode: u64,
        turn: &Arc<OwnedSemaphorePermit>,
    ) -> Result<(), Refused> {
        let (view, uid) = (Arc::clone(&self.view), self.uid);
        let again = blocking(turn, move || tcp::end(&*view, client, server, uid)).await?;
        if again == Some(inode) {
            Ok(())
        } else {
            Err(another_socket())
        }
    }

    /// The pass that finds what `want` names: the next to start.
    async fn scanned(self: &Arc<Self>, want: Want) -> Arc<Result<Scan, String>> {
        let (answer, answered) = oneshot::channel();
        let start = {
            let mut pass = self.pass.lock().unwrap_or_else(PoisonError::into_inner);
            match want {
                Want::Inode(inode) => pass.wanted.inode(inode),
                Want::Pair(client, server) => pass.wanted.pair(client, server),
            }
            pass.waiting.push(answer);
            !std::mem::replace(&mut pass.running, true)
        };
        if start {
            self.passes.spawn(Arc::clone(self).run());
        }
        answered
            .await
            .unwrap_or_else(|_| Arc::new(Err("the scan ended without an answer".to_owned())))
    }

    /// Passes, each for every caller waiting when it starts, until none is.
    async fn run(self: Arc<Self>) {
        loop {
            let (wanted, waiting) = {
                let mut pass = self.pass.lock().unwrap_or_else(PoisonError::into_inner);
                if pass.waiting.is_empty() {
                    pass.running = false;
                    return;
                }
                (
                    std::mem::take(&mut pass.wanted),
                    std::mem::take(&mut pass.waiting),
                )
            };
            let view = Arc::clone(&self.view);
            let scanned = tokio::task::spawn_blocking(move || {
                tcp::scan(&*view, &wanted).map_err(|err| err.to_string())
            })
            .await
            .unwrap_or_else(|_| Err("the scan panicked".to_owned()));
            let scanned = Arc::new(scanned);
            for answer in waiting {
                let _ = answer.send(Arc::clone(&scanned));
            }
        }
    }

    /// How many callers wait on the next pass.
    #[cfg(test)]
    fn waiting(&self) -> usize {
        self.pass
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .waiting
            .len()
    }
}

/// What one caller asks of a pass: who holds the socket of an inode the tables named, or the
/// caller's end of a connection, by its pair, where they list none.
#[derive(Debug, Clone, Copy)]
enum Want {
    Inode(u64),
    Pair(SocketAddr, SocketAddr),
}

impl Want {
    fn of(tabled: Option<u64>, client: SocketAddr, server: SocketAddr) -> Self {
        tabled.map_or(Self::Pair(client, server), Self::Inode)
    }
}

/// Why a caller isn't read by a socket that took its end of the connection.
fn another_socket() -> Refused {
    Refused::Changed("the caller's socket changed while it was read")
}

/// What a pass found, or why it found nothing.
fn scan_of(scanned: &Result<Scan, String>) -> Result<&Scan, Refused> {
    scanned
        .as_ref()
        .map_err(|why| Refused::Unreadable(io::Error::other(why.clone())))
}

/// `read` on a blocking thread, which holds `turn` until it ends.
async fn blocking<T: Send + 'static, E: From<Refused> + Send + 'static>(
    turn: &Arc<OwnedSemaphorePermit>,
    read: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<T, E> {
    let turn = Arc::clone(turn);
    tokio::task::spawn_blocking(move || {
        let _turn = turn;
        read()
    })
    .await
    .unwrap_or_else(|_| Err(Refused::Unreadable(io::Error::other("the reader panicked")).into()))
}

/// What one reading reads.
enum Job {
    Unix(Arc<OwnedFd>, Option<Connector>),
    Tcp(TcpEnds),
}

/// A TCP connection as `End::Tcp` names it.
#[derive(Clone, Copy)]
struct TcpEnds {
    client: SocketAddr,
    server: SocketAddr,
    daemon: Option<u64>,
}

/// Reads peers, at most `MAX_READING` at once, each on a blocking thread that holds its turn until
/// it ends: one given up on still counts, so a slow `/proc` can't take every thread. A read is late
/// when it waits its deadline for a turn, which TypeScript didn't bound, or then reads past its
/// deadline. One given up on keeps its own copy of the connection's fd until it ends, so the peer
/// sees the close no sooner. TCP callers take turns of their own, `MAX_READING` more, and hold
/// them through their passes, so a flood of HTTP requests can't make the socket's callers, the
/// CLI's and the hooks', late.
#[derive(Clone)]
pub(crate) struct Peers {
    turns: Arc<Semaphore>,
    tcp_turns: Arc<Semaphore>,
    deadline: Duration,
    read: Arc<ReadFn>,
    tcp: Arc<Tcp>,
    warned: Warned,
    probes: Probes<'static>,
}

/// Whether a Codex app-server runs in the session the pid given leads, or why that can't be said.
pub(crate) type Served = dyn Fn(i32) -> Result<bool, String> + Send + Sync;

/// This daemon's own line, its pid first and then each ancestor, or why it can't be read.
pub(crate) type DaemonLine = dyn Fn() -> Result<Vec<i32>, String> + Send + Sync;

/// What `reading_of` reads beyond the caller's own line, each only when the reading turns on it.
#[derive(Clone, Copy)]
pub(crate) struct Probes<'a> {
    pub(crate) served: &'a Served,
    pub(crate) daemon_line: &'a DaemonLine,
}

/// The probes that read this host.
const PROBES: Probes<'static> = Probes {
    served: &served_now,
    daemon_line: &daemon_line_now,
};

/// No session holds a Codex app-server, and the daemon's line holds no process of a caller's.
#[cfg(any(test, feature = "testing"))]
pub(crate) const UNPROBED: Probes<'static> = Probes {
    served: &|_| Ok(false),
    daemon_line: &|| Ok(Vec::new()),
};

/// `Served`, as `bazhen_peer::codex_server_in` reads the session.
fn served_now(leader: i32) -> Result<bool, String> {
    let Some(leader) = rustix::process::Pid::from_raw(leader) else {
        return Ok(false);
    };
    bazhen_peer::codex_server_in(leader).map_err(|refused| refused.to_string())
}

/// `DaemonLine`, as `bazhen_peer::of_pid` reads a caller's line, pinned across its walks.
fn daemon_line_now() -> Result<Vec<i32>, String> {
    let own = rustix::process::getpid();
    let read = bazhen_peer::of_pid(own, accepted_now()).map_err(|refused| refused.to_string())?;
    Ok(std::iter::once(own)
        .chain(read.ancestors)
        .map(Pid::as_raw_pid)
        .collect())
}

impl std::fmt::Debug for Peers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Peers")
            .field("deadline", &self.deadline)
            .finish_non_exhaustive()
    }
}

impl Default for Peers {
    fn default() -> Self {
        Self::with(READ, |socket, accepted: Accepted| {
            bazhen_peer::of(socket, accepted.at, accepted.connector)
        })
    }
}

impl Peers {
    pub(crate) fn with(
        deadline: Duration,
        read: impl Fn(BorrowedFd<'_>, Accepted) -> Result<Peer, Refused> + Send + Sync + 'static,
    ) -> Self {
        Self {
            turns: Arc::new(Semaphore::new(MAX_READING)),
            tcp_turns: Arc::new(Semaphore::new(MAX_READING)),
            deadline,
            read: Arc::new(read),
            warned: Warned::default(),
            probes: PROBES,
            #[cfg(target_os = "linux")]
            tcp: Arc::new(Tcp::new(
                Arc::new(tcp::Proc),
                rustix::process::geteuid().as_raw(),
                bazhen_peer::of_pid,
                None,
            )),
            #[cfg(target_os = "macos")]
            tcp: Arc::new(Tcp::new(
                Arc::new(tcp::Libproc),
                rustix::process::geteuid().as_raw(),
                bazhen_peer::of_pid,
                None,
            )),
        }
    }

    /// The warns about the callers these read, which they share with every copy of them.
    pub(crate) fn warned(&self) -> Warned {
        self.warned.clone()
    }

    /// What reads beyond a caller's own line.
    pub(crate) fn probes(&self) -> Probes<'static> {
        self.probes
    }

    /// These, reading beyond a caller's own line with `probes`.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn with_probes(self, probes: Probes<'static>) -> Self {
        Self { probes, ..self }
    }

    /// These, each reading given up on after `deadline`.
    #[cfg(test)]
    pub(crate) fn within(self, deadline: Duration) -> Self {
        Self { deadline, ..self }
    }

    /// These, reading TCP callers with `tcp`.
    #[cfg(test)]
    pub(crate) fn with_tcp(self, tcp: Arc<Tcp>) -> Self {
        Self { tcp, ..self }
    }

    /// Who is at the other end of `socket`. The deadline runs from the reading's turn, which a TCP
    /// caller holds through its pass too.
    pub(crate) async fn read(&self, socket: &PeerSocket) -> PeerRead {
        let accepted = socket.accepted;
        let job = match &socket.end {
            End::Unreadable(why) => return PeerRead::Unread(why.clone()),
            End::Retry(why) => return PeerRead::Retry(why.clone()),
            End::Unix(fd, connector) => Job::Unix(Arc::clone(fd), *connector),
            End::Tcp {
                client,
                server,
                daemon,
            } => Job::Tcp(TcpEnds {
                client: *client,
                server: *server,
                daemon: *daemon,
            }),
        };
        let turns = Arc::clone(match job {
            Job::Unix(..) => &self.turns,
            Job::Tcp(..) => &self.tcp_turns,
        });
        let Ok(Ok(turn)) = tokio::time::timeout(self.deadline, turns.acquire_owned()).await else {
            return PeerRead::Late;
        };
        let read = match job {
            Job::Tcp(ends) => return self.read_tcp(ends, accepted, turn).await,
            Job::Unix(fd, connector) => {
                let read = Arc::clone(&self.read);
                let accepted = Accepted {
                    at: accepted,
                    connector,
                };
                let reading = tokio::task::spawn_blocking(move || {
                    let _turn = turn;
                    read(fd.as_fd(), accepted).map(PeerRead::Read)
                });
                tokio::time::timeout(self.deadline, reading)
                    .await
                    .map(Result::ok)
            }
        };
        match read {
            Err(_) => PeerRead::Late,
            Ok(None) => PeerRead::Unread("the reader panicked".to_owned()),
            Ok(Some(Err(refused))) => unread(&refused),
            Ok(Some(Ok(read))) => read,
        }
    }

    /// Who holds the caller's end of `ends`, read again, whole, until the deadline each time the
    /// processes that may hold it unseen changed while they were read, as they do whenever some
    /// exit: such a change says nothing of the caller. What one reading found is kept only to refuse
    /// the caller by, as `Tries` says; and one a readable process holds the socket of by then is
    /// refused too, since it was handed there. Each reading after the first waits a pause and then a
    /// turn of its own, so callers read again leave turns for others.
    async fn read_tcp(
        &self,
        ends: TcpEnds,
        accepted: u64,
        mut turn: OwnedSemaphorePermit,
    ) -> PeerRead {
        let mut raced = None;
        let reading = async {
            let mut tries = Tries::default();
            let mut pause = FIRST_AGAIN;
            loop {
                let tcp = Arc::clone(&self.tcp);
                let TcpEnds {
                    client,
                    server,
                    daemon,
                } = ends;
                let read = tcp
                    .read(client, server, daemon, accepted, &mut tries, Arc::new(turn))
                    .await;
                match read {
                    Ok(Found::Held(_)) if raced.is_some() => {
                        return unread(&Refused::HolderChanged);
                    }
                    Ok(Found::Held(peers)) => return PeerRead::Held(peers),
                    Ok(Found::Unheld(peers)) => return PeerRead::Unheld(peers),
                    Err(Missed { why, again: false }) => return unseen(&why),
                    Err(Missed { why, again: true }) => raced = Some(unread(&why)),
                }
                tokio::time::sleep(pause).await;
                pause = pause.saturating_mul(2).min(LAST_AGAIN);
                turn = match Arc::clone(&self.tcp_turns).acquire_owned().await {
                    Ok(turn) => turn,
                    Err(_) => return PeerRead::Late,
                };
            }
        };
        let read = tokio::time::timeout(self.deadline, reading).await;
        read.unwrap_or_else(|_| raced.unwrap_or(PeerRead::Late))
    }
}

/// What a TCP caller refused for `why` reads as: held by nobody that was seen, as a tunnel's or a
/// proxy's end is, where its socket is another user's, or no process that can be read holds it, or,
/// as on macOS, none is found at all.
fn unseen(why: &Refused) -> PeerRead {
    match why {
        Refused::NoEnd | Refused::NoReadableHolder { .. } | Refused::Foreign { .. } => {
            PeerRead::Unheld(Vec::new())
        }
        why => unread(why),
    }
}

/// What a caller refused for `why` reads as.
fn unread(why: &Refused) -> PeerRead {
    if why.is_race() {
        PeerRead::Retry(why.to_string())
    } else {
        PeerRead::Unread(why.to_string())
    }
}

/// The processes the daemon's terminals run, as their locators record them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct TerminalPids {
    /// Each live agent terminal's root process: its holder's child.
    pub(crate) agents: HashMap<i32, AgentId>,
    /// Each live shell terminal's root process.
    pub(crate) shells: HashSet<i32>,
    /// The processes that run terminals: holders.
    pub(crate) runtimes: HashSet<i32>,
    /// The holders of agent terminals being respawned, each with its agent: the new process may
    /// run under one before the store records it.
    pub(crate) respawning: HashMap<i32, AgentId>,
}

/// The pids `terminals` record, as the TypeScript store read them.
pub(crate) fn terminal_pids(terminals: &[LiveTerminal]) -> TerminalPids {
    let mut pids = TerminalPids::default();
    for terminal in terminals {
        let (root, runtime) = pids_of(&terminal.locator);
        let agent = (terminal.kind != "shell")
            .then(|| terminal.agent_id.as_deref().and_then(AgentId::parse))
            .flatten();
        if let Some(runtime) = runtime {
            pids.runtimes.insert(runtime);
            if let Some(agent) = agent.clone().filter(|_| terminal.respawning) {
                pids.respawning.insert(runtime, agent);
            }
        }
        let Some(root) = root else { continue };
        if terminal.kind == "shell" {
            pids.shells.insert(root);
        } else if let Some(agent) = agent {
            pids.agents.insert(root, agent);
        }
    }
    pids
}

/// A locator's root process, its holder's child, and the holder that runs it, each where it
/// records one.
fn pids_of(locator: &str) -> (Option<i32>, Option<i32>) {
    let at = match bazhen_json::from_slice(locator.as_bytes()) {
        Ok(Value::Object(at)) => at,
        _ => serde_json::Map::new(),
    };
    let pid = |key: &str| at.get(key).and_then(pid_of);
    (pid("childPid"), pid("holderPid"))
}

/// The root process a terminal's locator records, as `terminal_pids` reads it.
pub(crate) fn root_of(locator: &str) -> Option<i32> {
    pids_of(locator).0
}

/// A pid a locator records, when JavaScript's `Number` of it is one: an integer past 1. One past
/// any pid's range is none, as no process can have it.
fn pid_of(value: &Value) -> Option<i32> {
    let n = js_number_of(value, false);
    // A whole number prints as its digits, which read as an integer; a fraction prints its point.
    (n > 1.0 && n <= f64::from(i32::MAX))
        .then(|| format!("{n}").parse().ok())
        .flatten()
}

/// JavaScript's `Number(value)`, of a JSON value: an array is its one element's, as its text is.
fn js_number_of(value: &Value, in_array: bool) -> f64 {
    match value {
        Value::Null => 0.0,
        Value::Bool(b) if !in_array => f64::from(u8::from(*b)),
        Value::Bool(_) | Value::Object(_) => f64::NAN,
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => js::number(s),
        Value::Array(items) => match items.as_slice() {
            [] => 0.0,
            [item] => js_number_of(item, true),
            _ => f64::NAN,
        },
    }
}

/// How a Codex tool call is known: by the app-server among the caller and its ancestors, or only by
/// the `CODEX_THREAD_ID` in its own environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Via {
    Server,
    Environment,
}

/// What a socket peer's process says of the caller. `Withheld` is outside every agent's terminal
/// with its environment unread, so only the thread the call presents can say it is Codex's.
/// `Unheld` is a TCP caller whose socket no readable process holds, though each process that may
/// hold it unseen reads as the human's, or that sshd itself holds: only a credential the request
/// carries can say it is the human's.
/// `Late` wasn't read by its deadline; `Raced` couldn't be told for sure, as what was read changed
/// meanwhile. `Respawning` is under the holder of the agent's terminal, which is being respawned,
/// in no process the store records yet: it names whom to wait for, never who the caller is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reading {
    Agent(AgentId, How),
    Codex(Via),
    Outside,
    Withheld,
    Unheld,
    Refused(String),
    Late,
    Raced,
    Respawning(AgentId),
}

/// How a caller reads as an agent's: the process read, the caller's own or one holding its socket,
/// and whether the agent's root process is it or an ancestor, or leads its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct How {
    pub(crate) pid: i32,
    pub(crate) by: By,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum By {
    Ancestry,
    Session,
}

impl How {
    /// Why `agent` is the caller, for a refusal to name the cause, such as a browser first started
    /// from an agent's terminal.
    pub(crate) fn of(&self, agent: &AgentId) -> String {
        let (pid, agent) = (self.pid, agent.as_str());
        match self.by {
            By::Ancestry => {
                format!("the caller, pid {pid}, was started from {agent}'s terminal")
            }
            By::Session => {
                format!("the caller, pid {pid}, is in {agent}'s terminal's session")
            }
        }
    }
}

impl Reading {
    /// Whether `self` and `other` are one caller, however each came to be it.
    fn is_as(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Agent(one, _), Self::Agent(another, _)) => one == another,
            _ => self == other,
        }
    }

    /// Whether the process says nothing but that it runs as the human, outside every agent's
    /// terminal.
    fn is_the_humans(&self) -> bool {
        matches!(self, Self::Outside | Self::Withheld)
    }
}

/// Whose process `peer` is: an agent's, when the agent's root process is it or an ancestor, or
/// leads its session; a Codex tool call, under an app-server nearer than any agent's root;
/// nobody's, from a shell's terminal or outside every one. A process under a runtime in no
/// terminal is refused rather than taken for the human.
///
/// A caller in an agent's session whose root isn't on its line was orphaned, and handed up to a
/// subreaper or init, so the line no longer says where it was started from: its session does.
/// Every process on the line is still one the caller descends from, and a session is joined only
/// by being forked into it. So an app-server on the line in that session was started under the
/// agent's root, nearer the caller, and it is a tool call; one in another session is above the
/// whole terminal, as a developer's Codex is above a `capped` that adopted the orphan, and it is
/// the agent's. Another agent's root on the line leads a session of its own, so it too is above
/// the session's root: that names two agents, and is refused rather than taken for either.
///
/// The session alone names the agent only where no Codex app-server runs in it, as `served` says.
/// One app-server serves every thread on its Codex home, from the session of whichever terminal
/// started it, so an orphan there may be any thread's tool call: it is refused. The session is
/// matched by its leader's pid, as the line is by its processes' pids. A process that leaves the
/// session, with `setsid`, is no longer read by it, and reads by its line and environment alone.
///
/// An app-server reaches each tool call through the process it starts for that call, its child on
/// the line. Where that child is on the daemon's own line too, it is the tool call that runs the
/// daemon, as when a developer's Codex runs `make` over `capped`, and the caller came from Bazhen's
/// own processes, as an orphan does that left its agent's session with `setsid` and was adopted by
/// the subreaper. It is no thread's tool call, so it is refused rather than taken for the thread it
/// names, or read as though no app-server were there, which would make an unmarked one the
/// human's. A process can't put an ancestor on its line, and every process on the daemon's line
/// has lived since before the daemon started, so a pid on both lines is one process. A daemon line
/// that can't be read refuses too. An orphan handed to init has no app-server on its line, and is
/// read by its environment alone, as before.
///
/// No tool call starts a holder or a terminal's root: the daemon starts a holder and orphans it,
/// and the holder starts the root. One of them between the caller and the app-server puts the
/// caller in Bazhen's terminal, under a server that runs Bazhen or adopted part of it, as one that
/// is a child subreaper does when the `capped` it ran the daemon over exits. That caller is
/// refused too, whatever made its line, and before the daemon's line is read. A lost terminal's
/// holder and root count as well: what ran it isn't proved gone, and a holder whose socket has
/// gone may still run. The pid of one that has gone may be another process's by now, so a tool
/// call can be refused for it, rarely; missing a holder that still runs would take its terminal's
/// process for a tool call. An agent's root there needs no check: the caller is read by it, or
/// refused, before it is taken for a tool call. Nor does the daemon: a line that holds it holds
/// the daemon's own line above it.
///
/// A respawn's holder starts the new process before it answers, and the store records the
/// process only once it has, so the process can call in between from under a recorded holder
/// and no recorded root. A caller under the holder of a terminal being respawned is told to
/// wait for it, as `Respawning`, rather than refused: once the new process is recorded it reads
/// as the agent, or is refused, by the rules above. It is never read as the agent before then,
/// since anything else under that holder looks the same.
pub(crate) fn reading_of(peer: &Peer, terminals: &TerminalPids, probes: Probes<'_>) -> Reading {
    let line: Vec<i32> = std::iter::once(peer.pid)
        .chain(peer.ancestors.iter().copied())
        .map(rustix::process::Pid::as_raw_pid)
        .collect();
    let agent_at = line
        .iter()
        .position(|pid| terminals.agents.contains_key(pid));
    let agent = agent_at
        .and_then(|at| line.get(at))
        .and_then(|pid| terminals.agents.get(pid));
    let marked_only = peer.codex_server == Some(peer.pid);
    let server_at = peer
        .codex_server
        .filter(|_| !marked_only)
        .and_then(|server| line.iter().position(|pid| *pid == server.as_raw_pid()));
    let session = peer.session.map(rustix::process::Pid::as_raw_pid);
    if let Some(orphaned_from) = session
        .filter(|session| !line.contains(session))
        .and_then(|session| terminals.agents.get(&session))
    {
        if let Some(above) = agent {
            return Reading::Refused(format!(
                "the caller is in agent {}'s terminal's session, yet runs under agent {}'s \
                 terminal",
                orphaned_from.as_str(),
                above.as_str()
            ));
        }
        if let Some(server_at) = server_at.filter(|_| peer.codex_server_session == peer.session) {
            return tool_call(&line, server_at, terminals, probes.daemon_line);
        }
        let leader = session.unwrap_or_default();
        return match (probes.served)(leader) {
            Ok(false) => {
                let pid = peer.pid.as_raw_pid();
                let by = By::Session;
                Reading::Agent(orphaned_from.clone(), How { pid, by })
            }
            Ok(true) => Reading::Refused(format!(
                "the caller is in agent {}'s terminal's session, where an app-server runs that \
                 any thread's tool call may have been started by",
                orphaned_from.as_str()
            )),
            Err(why) => Reading::Refused(format!(
                "the caller is in agent {}'s terminal's session, which can't be read for an \
                 app-server: {why}",
                orphaned_from.as_str()
            )),
        };
    }
    if let Some(server_at) = server_at
        && agent_at.is_none_or(|agent_at| server_at < agent_at)
    {
        return tool_call(&line, server_at, terminals, probes.daemon_line);
    }
    if let Some(agent) = agent {
        let pid = peer.pid.as_raw_pid();
        let by = By::Ancestry;
        return Reading::Agent(agent.clone(), How { pid, by });
    }
    if marked_only {
        return Reading::Codex(Via::Environment);
    }
    let outside = if peer.environment_withheld {
        Reading::Withheld
    } else {
        Reading::Outside
    };
    if line.iter().any(|pid| terminals.shells.contains(pid)) {
        return outside;
    }
    if let Some(runtime) = line.iter().find(|pid| terminals.runtimes.contains(pid)) {
        if let Some(agent) = terminals.respawning.get(runtime) {
            return Reading::Respawning(agent.clone());
        }
        return Reading::Refused(
            "the caller runs under Bazhen's runtime, in no terminal".to_owned(),
        );
    }
    outside
}

/// A tool call of the app-server at `server_at` on `line`, unless a holder or a shell's root is
/// below it there, or the server's child on the line is on the daemon's own line, as `reading_of`
/// says.
fn tool_call(
    line: &[i32],
    server_at: usize,
    terminals: &TerminalPids,
    daemon_line: &DaemonLine,
) -> Reading {
    if line
        .get(..server_at)
        .unwrap_or_default()
        .iter()
        .any(|pid| terminals.runtimes.contains(pid) || terminals.shells.contains(pid))
    {
        return Reading::Refused(
            "the caller runs in Bazhen's terminal, which no app-server above it started as a \
             tool call"
                .to_owned(),
        );
    }
    let Some(started) = server_at.checked_sub(1).and_then(|at| line.get(at)) else {
        return Reading::Codex(Via::Server);
    };
    match daemon_line() {
        Ok(daemon) if daemon.contains(started) => Reading::Refused(
            "the caller runs under the tool call that runs Bazhen's daemon, which is no \
             thread's"
                .to_owned(),
        ),
        Ok(_) => Reading::Codex(Via::Server),
        Err(why) => Reading::Refused(format!(
            "the caller runs under an app-server, and the daemon's own line, which says \
             whether that server runs the daemon, can't be read: {why}"
        )),
    }
}

/// How long a kind of warn is withheld after one is logged, however many callers it would say it of.
const WARN_EVERY: Duration = Duration::from_secs(60);

/// What a warn says of a caller. The set is closed, and each stands for every caller refused or
/// told to retry for the same reason, whatever pid or error its text names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Late,
    Unread,
    Retry,
    Unheld,
    NoHolder,
    HoldersDiffer,
    /// A process that was read, yet can't be placed as anyone's.
    Unplaced,
    /// What the caller presented isn't its own.
    Credentials,
    /// An agent on what isn't open to agents.
    Closed,
    /// A caller through a forwarder, with no device paired through it.
    Unpaired,
    /// A browser that asked to be paired and wasn't, for this reason.
    NotPaired(&'static str),
    /// A caller identified through the writer's connection, as no reader could open the store.
    Unopened,
}

/// The warns about callers, each kind logged at once the first time and then at most once in
/// `every`, with how many it withheld since. A caller can be refused on every request it makes, and
/// the log would grow by a line each. Nothing flushes a count when callers stop, so the last of a
/// burst can go unsaid until its kind comes again.
#[derive(Clone)]
pub(crate) struct Warned {
    every: Duration,
    now: Arc<dyn Fn() -> Instant + Send + Sync>,
    kinds: Arc<Mutex<HashMap<Kind, Slot>>>,
    /// The pids of the caller warned about, where a request's own copy knows them.
    caller: Option<String>,
}

struct Slot {
    logged: Instant,
    withheld: u64,
}

impl Default for Warned {
    fn default() -> Self {
        Self::new(WARN_EVERY, Instant::now)
    }
}

impl Warned {
    fn new(every: Duration, now: impl Fn() -> Instant + Send + Sync + 'static) -> Self {
        Self {
            every,
            now: Arc::new(now),
            kinds: Arc::default(),
            caller: None,
        }
    }

    /// These, each warn naming the caller's process: each one `read` found, else `named`.
    pub(crate) fn about(&self, read: Option<&PeerRead>, named: Option<Pid>) -> Self {
        let pids: Vec<String> = match read {
            Some(PeerRead::Read(peer)) => vec![peer.pid],
            Some(PeerRead::Held(peers)) if !peers.is_empty() => {
                peers.iter().map(|peer| peer.pid).collect()
            }
            _ => named.into_iter().collect(),
        }
        .into_iter()
        .map(|pid| pid.as_raw_pid().to_string())
        .collect();
        Self {
            caller: (!pids.is_empty()).then(|| format!(" (the caller: pid {})", pids.join(", "))),
            ..self.clone()
        }
    }

    /// How many of `kind` were withheld since the last logged, if this one is to be logged, and
    /// `None` if it is withheld too.
    fn due(&self, kind: Kind) -> Option<u64> {
        let now = (self.now)();
        let mut kinds = self.kinds.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(slot) = kinds.get_mut(&kind) else {
            kinds.insert(
                kind,
                Slot {
                    logged: now,
                    withheld: 0,
                },
            );
            return Some(0);
        };
        if now.saturating_duration_since(slot.logged) >= self.every {
            slot.logged = now;
            return Some(std::mem::take(&mut slot.withheld));
        }
        slot.withheld = slot.withheld.saturating_add(1);
        None
    }

    fn warn(&self, kind: Kind, message: &str) {
        let caller = self.caller.as_deref().unwrap_or_default();
        match self.due(kind) {
            None => {}
            Some(0) => tracing::warn!("{message}{caller}"),
            Some(withheld) => {
                tracing::warn!(
                    "{message}{caller} ({withheld} more like it since the last one logged)"
                );
            }
        }
    }

    /// Says a caller was refused for `why`, what it presented not being its own.
    pub(crate) fn credentials(&self, why: &str) {
        self.warn(Kind::Credentials, &format!("refused a caller: {why}"));
    }

    /// Says an agent was refused what isn't open to it, for `why`.
    pub(crate) fn closed(&self, why: &str) {
        self.warn(Kind::Closed, &format!("refused a caller: {why}"));
    }

    /// Says a browser that asked to be paired wasn't, for `why`, which holds nothing it sent.
    pub(crate) fn not_paired(&self, why: &'static str) {
        self.warn(
            Kind::NotPaired(why),
            &format!("didn't pair a browser: {why}"),
        );
    }

    /// Says a caller through a forwarder was refused for `why`.
    pub(crate) fn unpaired(&self, why: &str) {
        self.warn(Kind::Unpaired, &format!("refused a caller: {why}"));
    }

    /// Says a caller was refused as its connection named no two ends, for `why`.
    pub(crate) fn unconnected(&self, why: &str) {
        self.warn(Kind::Unread, &format!("refused a caller: {why}"));
    }

    /// `reading`, said where it refuses.
    fn placed(&self, reading: Reading) -> Reading {
        if let Reading::Refused(why) = &reading {
            self.warn(Kind::Unplaced, &format!("refused a caller: {why}"));
        }
        reading
    }

    /// Says a caller was identified through the writer's connection, as no reader could open the
    /// store, for `why`: every call would, until the daemon is restarted.
    pub(crate) fn store_unopened(&self, why: &str) {
        self.warn(
            Kind::Unopened,
            &format!(
                "a caller was identified through the store's writing connection, as a new one \
                 can't be used: {why}; if this persists, restart the daemon to open the store \
                 again"
            ),
        );
    }
}

/// The reading the guard takes: a peer that can't be read for sure is refused, never the human's,
/// one not read in time is late, and one that changed meanwhile raced. Each is logged with why,
/// since the caller may not say.
///
/// # Errors
///
/// `terminals`'.
pub(crate) fn reading<E>(
    read: PeerRead,
    warned: &Warned,
    probes: Probes<'_>,
    terminals: impl FnOnce() -> Result<TerminalPids, E>,
) -> Result<Reading, E> {
    Ok(match read {
        PeerRead::Late => {
            warned.warn(
                Kind::Late,
                "a caller's process wasn't read in time; it was told to try again",
            );
            Reading::Late
        }
        PeerRead::Unread(why) => {
            let why = format!("the caller's process can't be read for sure: {why}");
            warned.warn(Kind::Unread, &format!("refused a caller: {why}"));
            Reading::Refused(why)
        }
        PeerRead::Retry(why) => {
            warned.warn(
                Kind::Retry,
                &format!("a caller couldn't be told for sure; it was told to try again: {why}"),
            );
            Reading::Raced
        }
        PeerRead::Read(peer) => {
            let read = reading_of(&peer, &terminals()?, probes);
            warned.placed(if read.is_the_humans() && peer.is_sshd() {
                Reading::Refused(FORWARDED_SOCKET.to_owned())
            } else {
                read
            })
        }
        PeerRead::Held(peers) => held(&peers, warned, &terminals()?, probes),
        PeerRead::Unheld(peers) => unheld(&peers, warned, &terminals()?, probes),
    })
}

/// Why sshd itself is refused on the socket, which has no way to pair whoever it forwards for.
const FORWARDED_SOCKET: &str = "sshd itself calls: Bazhen's socket takes no forward. Forward a \
     port to the daemon's web port instead (docs/remote.md)";

/// What the processes that may hold a TCP caller's socket unseen say of it, where no process
/// holding it can be read: `Unheld` when each reads as the human's, else refused, naming the
/// first that doesn't, since it may be the caller.
fn unheld(
    peers: &[Peer],
    warned: &Warned,
    terminals: &TerminalPids,
    probes: Probes<'_>,
) -> Reading {
    let pending = peers.iter().find_map(|peer| {
        let pid = peer.pid.as_raw_pid();
        match reading_of(peer, terminals, probes) {
            Reading::Outside | Reading::Withheld => None,
            Reading::Agent(agent, how) => Some(format!(
                "no process holding the caller's socket can be read, and pid {pid}, which may \
                 hold it, is agent {agent}'s: {}",
                how.of(&agent)
            )),
            Reading::Codex(_) => Some(format!(
                "no process holding the caller's socket can be read, and pid {pid}, which may \
                 hold it, reads as an agent's tool call"
            )),
            Reading::Refused(why) => Some(format!(
                "no process holding the caller's socket can be read, and pid {pid}, which may \
                 hold it, can't be read for sure: {why}"
            )),
            Reading::Unheld | Reading::Late | Reading::Raced | Reading::Respawning(_) => {
                Some(format!(
                    "no process holding the caller's socket can be read, and pid {pid}, which \
                     may hold it, wasn't read"
                ))
            }
        }
    });
    match pending {
        Some(why) => {
            warned.warn(Kind::Unheld, &format!("refused a caller: {why}"));
            Reading::Refused(why)
        }
        None => Reading::Unheld,
    }
}

/// What the processes holding a TCP caller's socket say of it: their reading when they all agree,
/// else refused, since one of them may be an agent's. Where they read as the human's and one is
/// sshd itself, as it is of a browser's through `ssh -L`, nobody on this computer was seen to call.
fn held(peers: &[Peer], warned: &Warned, terminals: &TerminalPids, probes: Probes<'_>) -> Reading {
    let mut readings = peers.iter().map(|peer| reading_of(peer, terminals, probes));
    let refused = |kind, why: &str| {
        warned.warn(kind, &format!("refused a caller: {why}"));
        Reading::Refused(why.to_owned())
    };
    match readings.next() {
        None => refused(Kind::NoHolder, "no process holds the caller's socket"),
        Some(first) if readings.all(|other| other.is_as(&first)) => {
            if first.is_the_humans() && peers.iter().any(Peer::is_sshd) {
                Reading::Unheld
            } else {
                warned.placed(first)
            }
        }
        Some(_) => refused(
            Kind::HoldersDiffer,
            "the processes holding the caller's socket read as different callers",
        ),
    }
}

/// Readers that find a TCP caller from port 1000 to 7900 held by no process that can be read, and
/// `unseen` the processes that may hold it unseen, outside every terminal: as a caller through a
/// forwarder reads where `unseen` is pid 960. Pid 951 is one that changes while it is read.
#[cfg(test)]
pub(crate) fn through_a_forwarder(unseen: Vec<i32>) -> Peers {
    tests::tcp_readers(tests::View::of(1).unheld(vec![unseen], Vec::new())).0
}

/// The same, where no process that may hold the socket unseen is read, as on macOS.
#[cfg(test)]
pub(crate) fn through_a_forwarder_reading_no_candidate(unseen: Vec<i32>) -> Peers {
    tests::readers(
        Arc::new(tests::View::of(1).unheld(vec![unseen], Vec::new())),
        None,
    )
    .0
}

/// Readers that find a TCP caller from port 1000 to 7900 held by a process named `name`, outside
/// every terminal.
#[cfg(test)]
pub(crate) fn held_by(name: &'static str) -> Peers {
    tests::readers_as(Arc::new(tests::View::of(1)), None, move |at, _| {
        Ok(tests::named(name, Peer::unmarked(at, Vec::new())))
    })
    .0
}

/// Readers that find a TCP caller as macOS does, by its pair, over processes `holding` what each
/// gives, `None` for one whose descriptors can't be read: pid 900 under an agent's terminal, each
/// other under none.
#[cfg(test)]
pub(crate) fn by_pair(holding: Vec<(i32, Option<Vec<tcp::Open>>)>) -> Peers {
    tests::readers(Arc::new(tests::Pairs { holding }), None).0
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Condvar, Mutex};

    use rustix::process::Pid;

    use super::*;
    use crate::testing::{Gate, Opens, paused, runtime};
    use bazhen_peer::tcp::{Open, Stats, Unseen};

    const AGENT: &str = "agent_0190a1b2c3d47abc8def0123456789ab";
    const OTHER: &str = "agent_0190a1b2c3d47abc8def0123456789ac";

    /// `AGENT`'s terminal runs pid 100 and `OTHER`'s 200, a shell's 300, under a holder of pid 10.
    fn terminals() -> TerminalPids {
        TerminalPids {
            agents: HashMap::from([(100, id(AGENT)), (200, id(OTHER))]),
            shells: HashSet::from([300]),
            runtimes: HashSet::from([10]),
            respawning: HashMap::new(),
        }
    }

    fn id(text: &str) -> AgentId {
        AgentId::parse(text).unwrap()
    }

    fn pid(raw: i32) -> Pid {
        Pid::from_raw(raw).unwrap()
    }

    /// A peer with no Codex mark and its environment read; a session of 0 is none.
    fn chain(at: i32, session: i32, ancestors: &[i32]) -> Peer {
        Peer {
            pid: pid(at),
            name: String::new(),
            session: Pid::from_raw(session),
            codex_server: None,
            codex_server_session: None,
            environment_withheld: false,
            ancestors: ancestors.iter().copied().map(pid).collect(),
            names: vec![String::new(); ancestors.len()],
        }
    }

    /// `peer`, its process named `name`.
    pub(super) fn named(name: &str, peer: Peer) -> Peer {
        Peer {
            name: name.to_owned(),
            ..peer
        }
    }

    /// `line` under the Codex app-server `server`, which leads a session of its own.
    fn via(server: i32, line: Peer) -> Peer {
        Peer {
            codex_server: Some(pid(server)),
            codex_server_session: Some(pid(server)),
            ..line
        }
    }

    /// `line` with its app-server in session `session`; 0 is one led from outside the namespace.
    fn server_in(session: i32, line: Peer) -> Peer {
        Peer {
            codex_server_session: Pid::from_raw(session),
            ..line
        }
    }

    fn withheld(line: Peer) -> Peer {
        Peer {
            environment_withheld: true,
            ..line
        }
    }

    fn of(peers: &[Peer]) -> Vec<Reading> {
        peers
            .iter()
            .map(|p| reading_of(p, &terminals(), UNPROBED))
            .collect()
    }

    const SERVER: Reading = Reading::Codex(Via::Server);
    const ENVIRONMENT: Reading = Reading::Codex(Via::Environment);

    /// Agent `AGENT`'s caller, read at `pid`.
    fn agent(pid: i32, by: By) -> Reading {
        Reading::Agent(id(AGENT), How { pid, by })
    }

    #[test]
    fn names_the_agent_whose_pane_process_is_the_caller_or_its_nearest_such_ancestor() {
        assert_eq!(
            of(&[
                chain(100, 100, &[10, 1]),
                chain(150, 150, &[140, 100, 10, 1]),
                chain(250, 250, &[200, 100, 10, 1]),
            ]),
            [
                agent(100, By::Ancestry),
                agent(150, By::Ancestry),
                Reading::Agent(
                    id(OTHER),
                    How {
                        pid: 250,
                        by: By::Ancestry
                    }
                )
            ]
        );
    }

    #[test]
    fn names_the_agent_whose_pane_leads_the_session_of_a_caller_orphaned_away_from_it() {
        assert_eq!(of(&[chain(150, 100, &[1])]), [agent(150, By::Session)]);
    }

    #[test]
    fn names_nobody_for_a_caller_in_a_shells_terminal_or_outside_every_terminal() {
        assert_eq!(
            of(&[
                chain(350, 300, &[300, 10, 1]),
                chain(950, 900, &[900, 1]),
                chain(950, 0, &[1])
            ]),
            [Reading::Outside, Reading::Outside, Reading::Outside]
        );
    }

    #[test]
    fn reads_a_caller_under_a_codex_app_server_as_a_codex_tool_call_never_as_outside() {
        assert_eq!(
            of(&[
                via(900, chain(950, 950, &[900, 1])),
                via(900, chain(900, 900, &[1])),
                via(900, chain(950, 950, &[900, 300, 10, 1])),
                via(900, chain(950, 950, &[900, 15, 10, 1])),
                server_in(100, via(900, chain(950, 100, &[900, 1]))),
            ]),
            [SERVER, ENVIRONMENT, SERVER, SERVER, SERVER]
        );
    }

    #[test]
    fn reads_whichever_is_nearer_the_caller_a_codex_app_server_or_an_agents_process() {
        assert_eq!(
            of(&[
                via(900, chain(950, 950, &[900, 100, 10, 1])),
                via(900, chain(150, 150, &[100, 10, 900, 1])),
            ]),
            [SERVER, agent(150, By::Ancestry)]
        );
    }

    #[test]
    fn names_the_agent_whose_terminal_a_caller_marked_only_by_its_environment_runs_in() {
        assert_eq!(
            of(&[
                via(150, chain(150, 150, &[100, 10, 1])),
                via(150, chain(150, 100, &[1])),
                via(950, chain(950, 950, &[1])),
                via(350, chain(350, 300, &[300, 10, 1])),
            ]),
            [
                agent(150, By::Ancestry),
                agent(150, By::Session),
                ENVIRONMENT,
                ENVIRONMENT
            ]
        );
    }

    /// Callers orphaned out of their terminals, or under a holder orphaned out of the daemon, each
    /// read the same whether the orphan was handed to init or to a live subreaper that isn't init,
    /// pid 700, under its own ancestors 690 and 680.
    #[test]
    fn reads_a_caller_handed_to_a_subreaper_as_one_handed_to_init() {
        let callers = |subreaper: &[i32]| {
            let up = |below: &[i32]| [below, subreaper, &[1]].concat();
            [
                chain(150, 100, &up(&[])),
                via(950, chain(950, 950, &up(&[]))),
                chain(950, 0, &up(&[])),
                withheld(chain(950, 950, &up(&[]))),
                chain(15, 15, &up(&[10])),
            ]
        };
        let refused =
            Reading::Refused("the caller runs under Bazhen's runtime, in no terminal".to_owned());
        let read = [
            agent(150, By::Session),
            ENVIRONMENT,
            Reading::Outside,
            Reading::Withheld,
            refused,
        ];
        assert_eq!(
            [of(&callers(&[])), of(&callers(&[700, 690, 680]))],
            [read.clone(), read]
        );
    }

    /// A run's orphan, outside its pane's session, handed to a subreaper, pid 700, that runs under
    /// make and a shell inside a terminal: `AGENT`'s pane, pid 100, or a shell's, pid 300. Handed
    /// to init it read as outside every terminal; now its line reaches the terminal the run is in,
    /// and it reads as a process started from it, as every process of that run that isn't an
    /// orphan already does.
    #[test]
    fn reads_an_orphan_whose_subreaper_runs_in_a_terminal_as_started_from_that_terminal() {
        let orphan = |up: &[i32]| chain(950, 950, &[&[700, 690, 680], up, &[10, 1]].concat());
        assert_eq!(
            [
                of(&[chain(950, 950, &[1]), chain(950, 950, &[1])]),
                of(&[orphan(&[100]), orphan(&[300])])
            ],
            [
                vec![Reading::Outside, Reading::Outside],
                vec![agent(950, By::Ancestry), Reading::Outside]
            ]
        );
    }

    /// An orphan out of `AGENT`'s pane, pid 100, still in its session, handed to a subreaper, pid
    /// 700, under make and a shell beneath a Codex app-server, pid 900, that runs above the whole
    /// terminal. The app-server isn't in the pane's session, so it didn't start the orphan, which
    /// is the agent's, whatever the app-server's session is. One in the pane's session, as a
    /// managed app-server the pane's TUI started and that outlived it, did, and it is a tool call.
    #[test]
    fn reads_an_orphan_under_an_app_server_outside_its_session_as_the_sessions_agent() {
        let orphan = || chain(150, 100, &[700, 690, 680, 900, 1]);
        assert_eq!(
            of(&[
                via(900, orphan()),
                server_in(0, via(900, orphan())),
                server_in(300, via(900, orphan())),
                withheld(via(900, orphan())),
                server_in(100, via(900, orphan())),
            ]),
            [
                agent(150, By::Session),
                agent(150, By::Session),
                agent(150, By::Session),
                agent(150, By::Session),
                SERVER
            ]
        );
    }

    /// The shared app-server of `AGENT`'s pane, pid 100, runs in its session, so an orphan there
    /// under a developer's Codex, pid 900, may be another thread's tool call, as may one handed to
    /// init: refused, as is a session that can't be read. An app-server on the line in the session
    /// still reads as the server, and a caller with its root on its line as the agent.
    #[test]
    fn refuses_an_orphan_of_a_session_an_app_server_runs_in() {
        let orphan = || chain(150, 100, &[700, 690, 680, 900, 1]);
        let read = |served: &Served, peers: &[Peer]| -> Vec<Reading> {
            let probes = Probes { served, ..UNPROBED };
            peers
                .iter()
                .map(|p| reading_of(p, &terminals(), probes))
                .collect()
        };
        let runs = |leader: i32| Ok(leader == 100);
        let refused = Reading::Refused(format!(
            "the caller is in agent {AGENT}'s terminal's session, where an app-server runs that \
             any thread's tool call may have been started by"
        ));
        assert_eq!(
            read(
                &runs,
                &[
                    via(900, orphan()),
                    chain(150, 100, &[1]),
                    server_in(100, via(900, orphan())),
                    chain(150, 150, &[100, 10, 1]),
                ]
            ),
            [refused.clone(), refused, SERVER, agent(150, By::Ancestry)]
        );
        assert_eq!(
            read(&|_| Err("unlisted".to_owned()), &[via(900, orphan())]),
            [Reading::Refused(format!(
                "the caller is in agent {AGENT}'s terminal's session, which can't be read for an \
                 app-server: unlisted"
            ))]
        );
    }

    /// A developer's Codex app-server, pid 900, runs `make`, pid 690, from its tool call, pid 680,
    /// over a `capped`, pid 700, that runs the daemon, pid 600. An orphan that left `AGENT`'s
    /// session with `setsid` and was adopted by the subreaper reaches the server only through the
    /// tool call that runs the daemon: refused, in a session of its own or of an app-server's, and
    /// where the daemon's line can't be read. Another tool call of the server, pid 800, is one.
    #[test]
    fn refuses_a_caller_that_reaches_its_app_server_through_the_tool_call_that_runs_the_daemon() {
        let daemon: &DaemonLine = &|| Ok(vec![600, 700, 690, 680, 900, 1]);
        let unread: &DaemonLine = &|| Err("unlisted".to_owned());
        let read = |daemon_line: &DaemonLine, peer: Peer| {
            let probes = Probes {
                daemon_line,
                ..UNPROBED
            };
            reading_of(&peer, &terminals(), probes)
        };
        let orphan = |session| via(900, chain(150, session, &[700, 690, 680, 900, 1]));
        let launched = Reading::Refused(
            "the caller runs under the tool call that runs Bazhen's daemon, which is no \
             thread's"
                .to_owned(),
        );
        assert_eq!(
            [
                read(daemon, orphan(150)),
                read(daemon, server_in(100, orphan(100))),
                read(unread, orphan(150)),
                read(daemon, via(900, chain(850, 800, &[800, 900, 1]))),
            ],
            [
                launched.clone(),
                launched,
                Reading::Refused(
                    "the caller runs under an app-server, and the daemon's own line, which \
                     says whether that server runs the daemon, can't be read: unlisted"
                        .to_owned()
                ),
                SERVER
            ]
        );
    }

    /// A developer's Codex app-server, pid 900, is a child subreaper that ran the daemon, pid 600,
    /// over a `capped` that has since exited, so the server has adopted the daemon and its holder,
    /// pid 10. A caller with the holder or a shell's root, pid 300, between it and the server runs
    /// in Bazhen's terminal and is no tool call of the server: refused, whether in a session of its
    /// own or in `AGENT`'s with the server, and before the daemon's line is read. Another tool call
    /// of the server, pid 800, is one.
    #[test]
    fn refuses_a_caller_with_a_holder_or_a_shells_root_between_it_and_its_app_server() {
        let daemon: &DaemonLine = &|| Ok(vec![600, 900, 1]);
        let unread: &DaemonLine = &|| Err("unlisted".to_owned());
        let read = |daemon_line: &DaemonLine, peer: Peer| {
            let probes = Probes {
                daemon_line,
                ..UNPROBED
            };
            reading_of(&peer, &terminals(), probes)
        };
        let in_terminal = Reading::Refused(
            "the caller runs in Bazhen's terminal, which no app-server above it started as a \
             tool call"
                .to_owned(),
        );
        assert_eq!(
            [
                read(daemon, via(900, chain(350, 350, &[300, 10, 900, 1]))),
                read(daemon, via(900, chain(50, 50, &[10, 900, 1]))),
                read(daemon, via(900, chain(350, 350, &[300, 900, 1]))),
                read(
                    daemon,
                    server_in(100, via(900, chain(150, 100, &[10, 900, 1])))
                ),
                read(unread, via(900, chain(350, 350, &[300, 10, 900, 1]))),
                read(daemon, via(900, chain(850, 800, &[800, 900, 1]))),
            ],
            [
                in_terminal.clone(),
                in_terminal.clone(),
                in_terminal.clone(),
                in_terminal.clone(),
                in_terminal,
                SERVER
            ]
        );
    }

    /// The daemon's line is read only for a caller that would otherwise be a tool call: never for
    /// one with no app-server on its line, marked only, or nearer an agent's root.
    #[test]
    fn reads_the_daemons_line_only_for_a_caller_it_would_take_for_a_tool_call() {
        static READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let probes = Probes {
            daemon_line: &|| {
                READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Ok(Vec::new())
            },
            ..UNPROBED
        };
        let readings = [
            chain(150, 150, &[100, 10, 1]),
            chain(150, 100, &[1]),
            chain(950, 950, &[1]),
            via(950, chain(950, 950, &[1])),
            via(900, chain(150, 150, &[100, 10, 900, 1])),
        ]
        .map(|peer| reading_of(&peer, &terminals(), probes));
        assert_eq!(
            (readings, READS.load(std::sync::atomic::Ordering::Relaxed)),
            (
                [
                    agent(150, By::Ancestry),
                    agent(150, By::Session),
                    Reading::Outside,
                    ENVIRONMENT,
                    agent(150, By::Ancestry)
                ],
                0
            )
        );
    }

    #[test]
    fn reads_the_daemons_own_line_from_its_own_pid_up() {
        let line = daemon_line_now().unwrap();
        assert_eq!(
            line[..2],
            [
                rustix::process::getpid().as_raw_pid(),
                rustix::process::getppid().unwrap().as_raw_pid()
            ]
        );
    }

    /// An orphan in `OTHER`'s session, its root pid 200, handed to a subreaper that runs in
    /// `AGENT`'s pane, pid 100, with or without an app-server above it: it names two agents.
    #[test]
    fn refuses_an_orphan_of_one_agents_session_that_runs_under_another_agents_terminal() {
        let orphan = || chain(250, 200, &[700, 690, 680, 100, 10, 1]);
        let refused = Reading::Refused(format!(
            "the caller is in agent {OTHER}'s terminal's session, yet runs under agent {AGENT}'s \
             terminal"
        ));
        assert_eq!(
            of(&[orphan(), via(680, orphan())]),
            [refused.clone(), refused]
        );
    }

    #[test]
    fn refuses_a_caller_the_runtime_runs_in_no_terminal() {
        assert_eq!(
            of(&[chain(15, 15, &[10, 1])]),
            [Reading::Refused(
                "the caller runs under Bazhen's runtime, in no terminal".to_owned()
            )]
        );
    }

    #[test]
    fn tells_a_caller_under_a_terminal_being_respawned_to_wait_and_refuses_one_under_any_other() {
        let pids = TerminalPids {
            runtimes: HashSet::from([10, 20]),
            respawning: HashMap::from([(20, id(OTHER))]),
            ..terminals()
        };
        let read = |peer: Peer| reading_of(&peer, &pids, UNPROBED);
        let refused =
            Reading::Refused("the caller runs under Bazhen's runtime, in no terminal".to_owned());
        assert_eq!(
            [
                read(chain(25, 25, &[20, 1])),
                read(chain(26, 25, &[25, 20, 1])),
                read(withheld(chain(26, 25, &[25, 20, 1]))),
                read(chain(15, 15, &[10, 1])),
            ],
            [
                Reading::Respawning(id(OTHER)),
                Reading::Respawning(id(OTHER)),
                Reading::Respawning(id(OTHER)),
                refused,
            ]
        );
    }

    #[test]
    fn reads_a_recorded_root_or_a_shell_under_a_terminal_being_respawned_as_it_would_any_other() {
        let pids = TerminalPids {
            respawning: HashMap::from([(10, id(AGENT))]),
            ..terminals()
        };
        let read = |peer: Peer| reading_of(&peer, &pids, UNPROBED);
        assert_eq!(
            [
                read(chain(150, 150, &[100, 10, 1])),
                read(chain(250, 200, &[200, 10, 1])),
                read(chain(350, 300, &[300, 10, 1])),
                read(via(900, chain(950, 950, &[900, 1]))),
            ],
            [
                agent(150, By::Ancestry),
                Reading::Agent(
                    id(OTHER),
                    How {
                        pid: 250,
                        by: By::Ancestry
                    }
                ),
                Reading::Outside,
                SERVER,
            ]
        );
    }

    #[test]
    fn reads_a_caller_whose_environment_was_withheld_as_withheld_only_outside_every_agents_terminal()
     {
        let refused =
            Reading::Refused("the caller runs under Bazhen's runtime, in no terminal".to_owned());
        assert_eq!(
            of(&[
                withheld(chain(950, 950, &[900, 1])),
                withheld(chain(350, 300, &[300, 10, 1])),
                withheld(chain(150, 150, &[100, 10, 1])),
                withheld(chain(150, 100, &[1])),
                withheld(via(900, chain(950, 950, &[900, 1]))),
                withheld(chain(15, 15, &[10, 1])),
            ]),
            [
                Reading::Withheld,
                Reading::Withheld,
                agent(150, By::Ancestry),
                agent(150, By::Session),
                SERVER,
                refused
            ]
        );
    }

    fn live(kind: &str, agent_id: Option<&str>, locator: &str) -> LiveTerminal {
        LiveTerminal {
            kind: kind.to_owned(),
            agent_id: agent_id.map(str::to_owned),
            locator: locator.to_owned(),
            respawning: false,
        }
    }

    #[test]
    fn names_each_terminals_root_and_runtime_as_its_locator_records_them() {
        let pids = terminal_pids(&[
            live(
                "agent",
                Some(AGENT),
                r#"{"childPid":"100","holderPid":"10"}"#,
            ),
            live(
                "agent",
                Some(OTHER),
                r#"{"holderPid":"700","childPid":"701"}"#,
            ),
            live("shell", None, r#"{"childPid":300,"holderPid":"702"}"#),
        ]);
        assert_eq!(
            pids,
            TerminalPids {
                agents: HashMap::from([(100, id(AGENT)), (701, id(OTHER))]),
                shells: HashSet::from([300]),
                runtimes: HashSet::from([10, 700, 702]),
                respawning: HashMap::new(),
            }
        );
    }

    #[test]
    fn names_the_holder_of_each_agent_terminal_being_respawned_and_no_other() {
        let respawning = |kind: &str, agent: Option<&str>, locator: &str| LiveTerminal {
            respawning: true,
            ..live(kind, agent, locator)
        };
        let pids = terminal_pids(&[
            respawning(
                "agent",
                Some(AGENT),
                r#"{"childPid":"100","holderPid":"10"}"#,
            ),
            respawning("agent", Some(OTHER), r#"{"childPid":"201"}"#),
            respawning("agent", Some("agent_x"), r#"{"holderPid":"30"}"#),
            respawning(
                "shell",
                Some(AGENT),
                r#"{"childPid":"300","holderPid":"40"}"#,
            ),
            live(
                "agent",
                Some(OTHER),
                r#"{"childPid":"200","holderPid":"20"}"#,
            ),
        ]);
        assert_eq!(
            (pids.respawning, pids.agents),
            (
                HashMap::from([(10, id(AGENT))]),
                HashMap::from([(100, id(AGENT)), (201, id(OTHER)), (200, id(OTHER))])
            )
        );
    }

    #[test]
    fn takes_a_pid_as_javascripts_number_does_and_only_an_integer_past_1() {
        let root = |value: &str| {
            let pids = terminal_pids(&[live("shell", None, &format!(r#"{{"childPid":{value}}}"#))]);
            pids.shells.into_iter().next()
        };
        for (value, expected) in [
            ("42", Some(42)),
            (r#""42""#, Some(42)),
            (r#"" 42 ""#, Some(42)),
            (r#""0x2a""#, Some(42)),
            (r#""4.2e1""#, Some(42)),
            ("[42]", Some(42)),
            (r#"["42"]"#, Some(42)),
            ("[[42]]", Some(42)),
            ("42.0", Some(42)),
            ("1", None),
            ("0", None),
            ("-42", None),
            ("42.5", None),
            ("true", None),
            ("[true]", None),
            ("null", None),
            ("[]", None),
            ("[42, 43]", None),
            (r#"{"pid":42}"#, None),
            (r#""42abc""#, None),
            (r#""""#, None),
            ("2147483648", None),
        ] {
            assert_eq!(root(value), expected, "{value}");
        }
    }

    #[test]
    fn skips_a_terminal_whose_root_or_agent_isnt_one() {
        let pids = terminal_pids(&[
            live(
                "agent",
                Some("agent_x"),
                r#"{"childPid":"100","holderPid":"10"}"#,
            ),
            live("agent", None, r#"{"childPid":"101"}"#),
            live("agent", Some(AGENT), r#"{"holderPid":"11"}"#),
            live(
                "agent",
                Some(AGENT),
                r#"{"panePid":"102","serverPid":"12"}"#,
            ),
            live("agent", Some(AGENT), "[100]"),
            live("agent", Some(AGENT), "not json"),
            live("shell", None, r#""100""#),
        ]);
        assert_eq!(
            pids,
            TerminalPids {
                runtimes: HashSet::from([10, 11]),
                ..TerminalPids::default()
            }
        );
    }

    #[test]
    fn refuses_a_peer_it_cant_read_for_sure_never_taking_it_for_the_human_and_says_why() {
        let said = crate::shells::tests::Said::default();
        let _logging = said.logging();
        let read = |read| {
            reading(read, &Warned::default(), UNPROBED, || {
                Ok::<_, ()>(terminals())
            })
            .unwrap()
        };
        assert_eq!(
            [
                read(PeerRead::Unread("why".into())),
                read(PeerRead::Late),
                read(PeerRead::Read(chain(100, 100, &[1]))),
            ],
            [
                Reading::Refused("the caller's process can't be read for sure: why".into()),
                Reading::Late,
                agent(100, By::Ancestry),
            ]
        );
        assert_eq!(
            [
                said.times("refused a caller: the caller's process can't be read for sure: why"),
                said.times("a caller's process wasn't read in time; it was told to try again"),
            ],
            [1, 1]
        );
        assert_eq!(
            reading(
                PeerRead::Read(chain(100, 100, &[1])),
                &Warned::default(),
                UNPROBED,
                || Err("store")
            ),
            Err("store")
        );
    }

    /// A limiter on a clock that moves only as the test says, in seconds.
    fn warned_by(clock: &Arc<std::sync::atomic::AtomicU64>) -> Warned {
        let start = Instant::now();
        let clock = Arc::clone(clock);
        Warned::new(WARN_EVERY, move || {
            start + Duration::from_secs(clock.load(std::sync::atomic::Ordering::Relaxed))
        })
    }

    #[test]
    fn logs_the_first_refusal_of_a_reason_and_not_one_line_for_every_caller_after_it() {
        let said = crate::shells::tests::Said::default();
        let _logging = said.logging();
        let warned = warned_by(&Arc::default());
        for _ in 0..200 {
            let refused = reading(PeerRead::Unread("why".into()), &warned, UNPROBED, || {
                Ok::<_, ()>(terminals())
            });
            assert_eq!(
                refused,
                Ok(Reading::Refused(
                    "the caller's process can't be read for sure: why".into()
                ))
            );
        }
        assert_eq!(
            said.times("refused a caller: the caller's process can't be read for sure: why"),
            1
        );
        assert_eq!(said.times("more like it"), 0);
    }

    #[test]
    fn names_the_caller_s_process_in_each_refusal_it_logs_where_one_is_known() {
        let said = crate::shells::tests::Said::default();
        let _logging = said.logging();
        let in_no_terminal = chain(15, 15, &[10, 1]);
        for (read, named) in [
            (PeerRead::Unread("why".into()), Some(4242)),
            (PeerRead::Read(in_no_terminal.clone()), Some(4242)),
            (PeerRead::Held(vec![in_no_terminal.clone()]), None),
            (PeerRead::Unread("why".into()), None),
        ] {
            let warned = Warned::default().about(Some(&read), named.and_then(Pid::from_raw));
            reading(read, &warned, UNPROBED, || Ok::<_, ()>(terminals())).unwrap();
        }
        let lines: Vec<String> = said
            .text()
            .lines()
            .map(|line| line.split_once("refused a caller: ").unwrap().1.to_owned())
            .collect();
        let unplaced = "the caller runs under Bazhen's runtime, in no terminal";
        assert_eq!(
            lines,
            [
                "the caller's process can't be read for sure: why (the caller: pid 4242)"
                    .to_owned(),
                format!("{unplaced} (the caller: pid 15)"),
                format!("{unplaced} (the caller: pid 15)"),
                "the caller's process can't be read for sure: why".to_owned(),
            ]
        );
    }

    #[test]
    fn logs_the_first_of_each_reason_whatever_was_logged_of_the_others() {
        let said = crate::shells::tests::Said::default();
        let _logging = said.logging();
        let warned = warned_by(&Arc::default());
        let under = |at: i32| chain(at, at, &[100, 10, 1]);
        let reads = [
            PeerRead::Late,
            PeerRead::Unread("why".into()),
            PeerRead::Retry("it moved".into()),
            PeerRead::Held(vec![]),
            PeerRead::Held(vec![under(150), chain(950, 950, &[1])]),
            PeerRead::Unheld(vec![under(150)]),
        ];
        for _ in 0..3 {
            for read in reads.clone() {
                reading(read, &warned, UNPROBED, || Ok::<_, ()>(terminals())).unwrap();
            }
        }
        assert_eq!(said.text().lines().count(), 6);
        for line in [
            "a caller's process wasn't read in time; it was told to try again",
            "refused a caller: the caller's process can't be read for sure: why",
            "a caller couldn't be told for sure; it was told to try again: it moved",
            "refused a caller: no process holds the caller's socket",
            "refused a caller: the processes holding the caller's socket read as different callers",
            "refused a caller: no process holding the caller's socket can be read, and pid 150, \
             which may hold it, is agent",
        ] {
            assert_eq!(said.times(line), 1, "{line}");
        }
    }

    #[test]
    fn logs_a_reason_again_after_the_interval_with_how_many_it_withheld_and_counts_afresh() {
        let said = crate::shells::tests::Said::default();
        let _logging = said.logging();
        let clock = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let warned = warned_by(&clock);
        let late = |at: u64| {
            clock.store(at, std::sync::atomic::Ordering::Relaxed);
            reading(PeerRead::Late, &warned, UNPROBED, || {
                Ok::<_, ()>(terminals())
            })
            .unwrap()
        };
        let every = WARN_EVERY.as_secs();
        for at in [0, 1, 2, every - 1] {
            assert_eq!(late(at), Reading::Late);
        }
        assert_eq!(said.times("it was told to try again"), 1);
        late(every);
        assert_eq!(said.times("it was told to try again"), 2);
        assert_eq!(said.times("(3 more like it since the last one logged)"), 1);
        late(every + 1);
        late(2 * every);
        assert_eq!(said.times("it was told to try again"), 3);
        assert_eq!(said.times("(1 more like it since the last one logged)"), 1);
    }

    fn socket() -> (PeerSocket, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (PeerSocket::accepted_now(ours.as_fd()), theirs)
    }

    #[test]
    fn reads_a_reading_still_running_at_its_deadline_as_late_and_one_done_by_then_as_read() {
        let gate = Arc::new(Gate::default());
        let waiting = Arc::clone(&gate);
        let reader = Peers::with(READ, move |_, _| {
            waiting.wait();
            Err(Refused::Endless)
        });
        let (peer, _theirs) = socket();
        let runtime = paused();
        let _opens = Opens(Arc::clone(&gate));
        runtime.block_on(async {
            let tasks = tokio_util::task::TaskTracker::new();
            let read = tasks.spawn({
                let reader = reader.clone();
                let peer = peer.clone();
                async move { reader.read(&peer).await }
            });
            gate.started_by(1).await;
            tokio::time::advance(READ.saturating_sub(Duration::from_millis(1))).await;
            tokio::task::yield_now().await;
            assert!(!read.is_finished());
            tokio::time::advance(Duration::from_millis(1)).await;
            assert_eq!(read.await.unwrap(), PeerRead::Late);
            gate.open();
            assert_eq!(
                reader.read(&peer).await,
                PeerRead::Unread(Refused::Endless.to_string())
            );
        });
    }

    #[test]
    fn gives_a_read_that_waited_for_its_turn_its_whole_deadline_to_read() {
        let first = Arc::new(Gate::default());
        let ninth = Arc::new(Gate::default());
        let (holding, reading) = (Arc::clone(&first), Arc::clone(&ninth));
        let calls = Arc::new(AtomicUsize::new(0));
        let reader = Peers::with(READ, move |_, _| {
            if calls.fetch_add(1, Ordering::SeqCst) < MAX_READING {
                holding.wait();
            } else {
                reading.wait();
            }
            Err(Refused::Endless)
        });
        let (peer, _theirs) = socket();
        let runtime = paused();
        let _opens = (Opens(Arc::clone(&first)), Opens(Arc::clone(&ninth)));
        runtime.block_on(async {
            let tasks = tokio_util::task::TaskTracker::new();
            let read = |reader: &Peers| {
                let reader = reader.clone();
                let peer = peer.clone();
                tasks.spawn(async move { reader.read(&peer).await })
            };
            let held: Vec<_> = (0..MAX_READING).map(|_| read(&reader)).collect();
            first.started_by(MAX_READING).await;
            let waiting = read(&reader);
            settle().await;
            tokio::time::advance(Duration::from_millis(1500)).await;
            first.open();
            ninth.started_by(1).await;
            for held in held {
                assert_eq!(
                    held.await.unwrap(),
                    PeerRead::Unread(Refused::Endless.to_string())
                );
            }
            // Past two seconds from the request, but one into the read: it reads in time.
            tokio::time::advance(Duration::from_secs(1)).await;
            settle().await;
            assert!(!waiting.is_finished());
            ninth.open();
            assert_eq!(
                waiting.await.unwrap(),
                PeerRead::Unread(Refused::Endless.to_string())
            );
        });
    }

    /// Lets every task the runtime has woken run.
    async fn settle() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn reads_no_more_than_eight_at_once_and_answers_late_one_still_waiting_for_a_turn_at_its_deadline()
     {
        let gate = Arc::new(Gate::default());
        let waiting = Arc::clone(&gate);
        let reader = Peers::with(Duration::from_millis(10), move |_, _| {
            waiting.wait();
            Err(Refused::Endless)
        });
        let (peer, _theirs) = socket();
        let runtime = runtime();
        let _opens = Opens(Arc::clone(&gate));
        runtime.block_on(async {
            let tasks = tokio_util::task::TaskTracker::new();
            let reads: Vec<_> = (0..=MAX_READING)
                .map(|_| {
                    let reader = reader.clone();
                    let peer = peer.clone();
                    tasks.spawn(async move { reader.read(&peer).await })
                })
                .collect();
            gate.started_by(MAX_READING).await;
            // The eight given up on still hold their turns; the ninth never had one.
            for read in reads {
                let read = tokio::time::timeout(Duration::from_secs(5), read).await;
                assert_eq!(read.map(Result::unwrap), Ok(PeerRead::Late));
            }
            assert_eq!(gate.started.load(Ordering::SeqCst), MAX_READING);
            assert_eq!(reader.read(&peer).await, PeerRead::Late);
            gate.open();
            let by = std::time::Instant::now() + Duration::from_secs(10);
            let mut read = reader.read(&peer).await;
            while read == PeerRead::Late && std::time::Instant::now() < by {
                tokio::time::sleep(Duration::from_millis(1)).await;
                read = reader.read(&peer).await;
            }
            assert_eq!(read, PeerRead::Unread(Refused::Endless.to_string()));
        });
    }

    /// `/proc` as a test sets it out: one table line per connection, each caller's socket held by
    /// a process of its own; the first pass waits until `open`. `hidden` are the processes whose
    /// descriptors can't be read, in each pass (the last for every later one), and `rings` those
    /// holding an `io_uring`.
    pub(super) struct View {
        lines: Vec<String>,
        holders: Vec<(i32, u64)>,
        hidden: Vec<Vec<i32>>,
        rings: Vec<i32>,
        /// From which read of the tables on the first caller's socket is another, inode 99.
        renumbered: Option<usize>,
        tables_read: AtomicUsize,
        /// A process that holds the first caller's socket in the second pass alone, readably.
        late: Option<i32>,
        /// A process that holds the first caller's socket from the third pass on, readably.
        handed: Option<i32>,
        /// A process that goes before its `stat` is read.
        went: Option<i32>,
        /// Whether `holders` are gone by the second pass.
        fleeting: bool,
        /// Whether each pass finds a process of its own, pid 5000 and up, whose descriptors can't
        /// be read.
        churning: bool,
        /// A process that started again, at another start, by the second pass.
        restarted: Option<i32>,
        /// What a holder's descriptor reads once its line has been read, if not its socket.
        moved: Option<i32>,
        passes: AtomicUsize,
        open: (Mutex<bool>, Condvar),
    }

    impl View {
        /// Callers from ports 1000, 1001, … to the daemon's 7900, each held by pid 900 + its index.
        pub(super) fn of(callers: usize) -> Self {
            Self {
                lines: (0..callers)
                    .map(|at| {
                        format!(
                            "{at:4}: 0100007F:{:04X} 0100007F:1EDC 01 00000000:00000000 \
                             00:00000000 00000000  1000        0 {} 1 0000000000000000 20 0 0 \
                             10 -1",
                            1000 + at,
                            70 + at
                        )
                    })
                    .collect(),
                holders: (0..callers)
                    .map(|at| (900 + i32::try_from(at).unwrap(), 70 + at as u64))
                    .collect(),
                hidden: Vec::new(),
                rings: Vec::new(),
                renumbered: None,
                tables_read: AtomicUsize::new(0),
                late: None,
                handed: None,
                went: None,
                fleeting: false,
                churning: false,
                restarted: None,
                moved: None,
                passes: AtomicUsize::new(0),
                open: (Mutex::new(true), Condvar::new()),
            }
        }

        /// These callers' sockets held by no process that can be read, and maybe by `hidden`, by
        /// pass, and `rings`.
        pub(super) fn unheld(self, hidden: Vec<Vec<i32>>, rings: Vec<i32>) -> Self {
            Self {
                holders: Vec::new(),
                hidden,
                rings,
                ..self
            }
        }

        fn shut(self) -> Self {
            *self.open.0.lock().unwrap() = false;
            self
        }

        fn let_through(&self) {
            *self.open.0.lock().unwrap() = true;
            self.open.1.notify_all();
        }
    }

    impl ProcView for View {
        fn gone(&self, error: &io::Error) -> bool {
            tcp::gone_from_proc(error)
        }
        fn tables(&self) -> io::Result<Option<Vec<String>>> {
            let read = self.tables_read.fetch_add(1, Ordering::SeqCst);
            let lines = self.lines.join("\n");
            let lines = if self.renumbered.is_some_and(|from| read >= from) {
                lines.replacen(" 0 70 1 ", " 0 99 1 ", 1)
            } else {
                lines
            };
            Ok(Some(vec![lines, String::new()]))
        }
        fn processes(&self) -> io::Result<Vec<Pid>> {
            let pass = self.passes.fetch_add(1, Ordering::SeqCst);
            if pass == 0 {
                let open = self.open.0.lock().unwrap();
                let (_open, waited) = self
                    .open
                    .1
                    .wait_timeout_while(open, Duration::from_secs(10), |open| !*open)
                    .unwrap();
                assert!(!waited.timed_out(), "the first pass was never let through");
            }
            let hidden = self
                .hidden
                .get(pass)
                .or(self.hidden.last())
                .map_or(&[][..], Vec::as_slice);
            Ok(self
                .holders
                .iter()
                .filter(|_| pass == 0 || !self.fleeting)
                .map(|(p, _)| *p)
                .chain(hidden.iter().copied())
                .chain(self.rings.iter().copied())
                .chain(self.late.filter(|_| pass == 1))
                .chain(self.handed.filter(|_| pass > 1))
                .chain(self.churning.then(|| 5000 + i32::try_from(pass).unwrap()))
                .map(pid)
                .collect())
        }
        fn descriptors(&self, at: Pid) -> io::Result<Vec<(u32, Open)>> {
            if self.rings.contains(&at.as_raw_pid()) {
                return Ok(vec![(3, Open::IoUring)]);
            }
            if [self.late, self.handed].contains(&Some(at.as_raw_pid())) {
                return Ok(vec![(3, Open::Socket(70))]);
            }
            match self.holders.iter().find(|(p, _)| pid(*p) == at) {
                Some((_, inode)) => Ok(vec![(3, Open::Socket(*inode))]),
                None => Err(io::ErrorKind::PermissionDenied.into()),
            }
        }
        fn descriptor(&self, at: Pid, fd: u32) -> io::Result<Open> {
            if self.moved == Some(at.as_raw_pid()) {
                return Ok(Open::Socket(1));
            }
            Ok(self
                .descriptors(at)?
                .remove(usize::try_from(fd).unwrap() - 3)
                .1)
        }
        fn unseen(&self, at: Pid) -> Unseen {
            tcp::unseen_in(self, at)
        }
    }

    impl Stats for View {
        fn stat(&self, at: Pid) -> io::Result<Vec<u8>> {
            let raw = at.as_raw_pid();
            if self.went == Some(raw) {
                return Err(io::ErrorKind::NotFound.into());
            }
            let again = self.restarted == Some(raw) && self.passes.load(Ordering::SeqCst) > 1;
            Ok(format!(
                "{raw} (p) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 {} 0 0",
                100 + raw + if again { 1000 } else { 0 }
            )
            .into_bytes())
        }
        fn tasks(&self, at: Pid) -> io::Result<Vec<Pid>> {
            Ok(vec![at])
        }
    }

    /// Readers of TCP callers through `view`, each holder read as a line under `AGENT`'s pane
    /// when it is pid 900, else outside every terminal; and each process that may hold a socket
    /// unseen so too when it is pid 950, as changed while read when it is 951, and as one with a
    /// process on its line that can't be read when it is 952.
    pub(super) fn tcp_readers(view: View) -> (Peers, Arc<Tcp>) {
        tcp_readers_of(Arc::new(view))
    }

    fn tcp_readers_of(view: Arc<View>) -> (Peers, Arc<Tcp>) {
        readers(
            view,
            Some(Arc::new(|candidate: Candidate| {
                match candidate.pid.as_raw_pid() {
                    950 => Ok(chain(950, 950, &[100, 10, 1])),
                    951 => Err(Refused::Changed("it went")),
                    952 => Err(Refused::Unreadable(io::ErrorKind::PermissionDenied.into())),
                    at => Ok(chain(at, at, &[1])),
                }
            })),
        )
    }

    /// Readers of TCP callers through `view`, pid 900 under an agent's terminal and every other
    /// holder under none, each process that may hold a socket unseen read by `candidate`.
    pub(super) fn readers(
        view: Arc<dyn ProcView + Send + Sync>,
        candidate: Option<Arc<CandidateFn>>,
    ) -> (Peers, Arc<Tcp>) {
        readers_as(view, candidate, |at, _| {
            Ok(if at.as_raw_pid() == 900 {
                chain(900, 900, &[100, 10, 1])
            } else {
                chain(at.as_raw_pid(), at.as_raw_pid(), &[1])
            })
        })
    }

    /// The same, each holder read by `read`.
    pub(super) fn readers_as(
        view: Arc<dyn ProcView + Send + Sync>,
        candidate: Option<Arc<CandidateFn>>,
        read: impl Fn(Pid, u64) -> Result<Peer, Refused> + Send + Sync + 'static,
    ) -> (Peers, Arc<Tcp>) {
        let tcp = Arc::new(Tcp::new(view, 1000, read, candidate));
        let peers = Peers::with(READ, |_, _| Err(Refused::Endless)).with_tcp(Arc::clone(&tcp));
        (peers, tcp)
    }

    /// A view as macOS's reads: no tables, and each process's descriptors as `holding` gives
    /// them, `None` for one whose descriptors can't be read.
    pub(super) struct Pairs {
        pub(super) holding: Vec<(i32, Option<Vec<Open>>)>,
    }

    impl ProcView for Pairs {
        fn gone(&self, error: &io::Error) -> bool {
            tcp::gone_from_libproc(error)
        }
        fn tables(&self) -> io::Result<Option<Vec<String>>> {
            Ok(None)
        }
        fn processes(&self) -> io::Result<Vec<Pid>> {
            Ok(self.holding.iter().map(|(at, _)| pid(*at)).collect())
        }
        fn descriptors(&self, at: Pid) -> io::Result<Vec<(u32, Open)>> {
            match self.holding.iter().find(|(p, _)| pid(*p) == at) {
                Some((_, Some(opens))) => Ok((3..).zip(opens.iter().copied()).collect()),
                Some((_, None)) => Err(io::ErrorKind::PermissionDenied.into()),
                None => Err(io::ErrorKind::NotFound.into()),
            }
        }
        fn descriptor(&self, at: Pid, fd: u32) -> io::Result<Open> {
            self.descriptors(at)?
                .into_iter()
                .find(|(f, _)| *f == fd)
                .map(|(_, open)| open)
                .ok_or_else(|| io::ErrorKind::NotFound.into())
        }
        fn unseen(&self, at: Pid) -> Unseen {
            Unseen::Candidate(Candidate {
                pid: at,
                started: 0,
            })
        }
    }

    /// Once `done`, or 5 s on, letting every other task run meanwhile.
    async fn until(done: impl Fn() -> bool) {
        let by = std::time::Instant::now() + Duration::from_secs(5);
        while !done() && std::time::Instant::now() < by {
            tokio::task::yield_now().await;
        }
    }

    fn from_port(port: u16) -> PeerSocket {
        PeerSocket::tcp(
            Ok(SocketAddr::from(([127, 0, 0, 1], port))),
            Ok(SocketAddr::from(([127, 0, 0, 1], 7900))),
            Ok(None),
        )
    }

    #[test]
    fn finds_it_reads_http_callers_only_where_its_own_call_is_held_by_it_alone() {
        let held =
            |pids: &[i32]| PeerRead::Held(pids.iter().map(|&at| chain(at, at, &[1])).collect());
        let unidentified = |why: &str| HttpCallers::Unidentified {
            why: why.to_owned(),
        };
        assert_eq!(
            [
                found_itself(held(&[900]), 900),
                found_itself(held(&[900, 901]), 900),
                found_itself(held(&[901]), 900),
                found_itself(held(&[]), 900),
                found_itself(PeerRead::Unread("hidden".to_owned()), 900),
                found_itself(PeerRead::Retry("moved".to_owned()), 900),
                found_itself(PeerRead::Late, 900),
                found_itself(PeerRead::Unheld(vec![chain(900, 900, &[1])]), 900),
            ],
            [
                HttpCallers::Identified,
                unidentified("calling itself, pid 900, it found its socket held by 900, 901"),
                unidentified("calling itself, pid 900, it found its socket held by 901"),
                unidentified("calling itself, pid 900, it found its socket held by none"),
                unidentified("hidden"),
                unidentified("moved"),
                unidentified("its own call wasn't read in time"),
                unidentified("no process holding its own call's socket can be read"),
            ]
        );
    }

    /// The daemon's own call is read as any HTTP caller's: on this host, as its own process,
    /// through `/proc` or libproc; where the view doesn't show it, not at all.
    #[test]
    fn calls_itself_to_find_whether_it_can_tell_who_calls_it_over_http() {
        let (hidden, _) = tcp_readers(View::of(0));
        assert_eq!(
            runtime().block_on(async {
                [
                    calling_itself(&hidden).await,
                    calling_itself(&Peers::default()).await,
                ]
            }),
            [
                HttpCallers::Unidentified {
                    why: "no process holding its own call's socket can be read".to_owned()
                },
                HttpCallers::Identified,
            ]
        );
    }

    #[test]
    fn reads_a_tcp_caller_as_the_processes_holding_its_socket() {
        let (peers, _) = tcp_readers(View::of(2));
        runtime().block_on(async {
            assert_eq!(
                [
                    peers.read(&from_port(1000)).await,
                    peers.read(&from_port(1001)).await
                ],
                [
                    PeerRead::Held(vec![chain(900, 900, &[100, 10, 1])]),
                    PeerRead::Held(vec![chain(901, 901, &[1])]),
                ]
            );
        });
    }

    /// TCP callers holding every turn they have, their pass held up, leave the socket's callers
    /// turns of their own: a socket caller is read in time.
    #[test]
    fn reads_a_socket_caller_in_time_while_tcp_callers_hold_every_turn_theirs_have() {
        let view = Arc::new(View::of(MAX_READING).shut());
        let tcp = Arc::new(Tcp::new(
            Arc::clone(&view) as Arc<View>,
            1000,
            |at, _| Ok(chain(at.as_raw_pid(), 0, &[1])),
            Some(Arc::new(|_| Err(Refused::Endless))),
        ));
        let peers = Peers::with(READ, |_, _| Ok(chain(5, 5, &[1]))).with_tcp(tcp);
        let (unix, _theirs) = socket();
        let (held, read, tcp_reads) = runtime().block_on(async {
            let mut tcp_reads = tokio::task::JoinSet::new();
            for at in 0..MAX_READING {
                let peers = peers.clone();
                let port = 1000 + u16::try_from(at).unwrap();
                tcp_reads.spawn(async move { peers.read(&from_port(port)).await });
            }
            until(|| peers.tcp_turns.available_permits() == 0).await;
            let held = peers.tcp_turns.available_permits();
            let read = peers.read(&unix).await;
            view.let_through();
            (held, read, tcp_reads.join_all().await)
        });
        assert_eq!(
            (held, read, tcp_reads.len()),
            (0, PeerRead::Read(chain(5, 5, &[1])), MAX_READING)
        );
    }

    #[test]
    fn finds_the_holders_of_tcp_callers_that_wait_together_in_one_pass() {
        let view = Arc::new(View::of(3).shut());
        let tcp = Arc::new(Tcp::new(
            Arc::clone(&view) as Arc<View>,
            1000,
            |at, _| Ok(chain(at.as_raw_pid(), 0, &[1])),
            Some(Arc::new(|_| Err(Refused::Endless))),
        ));
        let peers = Peers::with(READ, |_, _| Err(Refused::Endless)).with_tcp(Arc::clone(&tcp));
        let reads = runtime().block_on(async {
            let sockets = [1000, 1001, 1002].map(from_port);
            let later = async {
                until(|| view.passes.load(Ordering::SeqCst) == 1).await;
                let let_through = async {
                    until(|| tcp.waiting() == 2).await;
                    view.let_through();
                };
                let (b, c, ()) = tokio::join!(
                    peers.read(&sockets[1]),
                    peers.read(&sockets[2]),
                    let_through
                );
                (b, c)
            };
            let (a, (b, c)) = tokio::join!(peers.read(&sockets[0]), later);
            [a, b, c]
        });
        assert_eq!(
            (reads, view.passes.load(Ordering::SeqCst)),
            (
                [900, 901, 902].map(|at| PeerRead::Held(vec![chain(at, 0, &[1])])),
                2
            )
        );
    }

    /// Where no candidate is read, a caller whose socket no readable process holds is held by
    /// nobody that was seen, however many may hold it unseen: as a tunnel's end is.
    #[test]
    fn reads_a_tcp_caller_no_readable_process_holds_as_held_by_nobody_where_no_candidate_is_read() {
        let (unread, _) = readers(Arc::new(View::of(1).unheld(vec![vec![960]], vec![])), None);
        let (read, _) = tcp_readers(View::of(1).unheld(vec![vec![960]], vec![]));
        let [unread, read] = runtime().block_on(async {
            [
                unread.read(&from_port(1000)).await,
                read.read(&from_port(1000)).await,
            ]
        });
        assert_eq!(
            [unread, read],
            [
                PeerRead::Unheld(vec![]),
                PeerRead::Unheld(vec![chain(960, 960, &[1])]),
            ]
        );
    }

    #[test]
    fn tells_a_caller_that_changed_while_it_was_read_to_try_again() {
        let (peer, _theirs) = socket();
        let changing = Peers::with(READ, |_, _| Err(Refused::Changed("it moved")));
        let (moving, _) = tcp_readers(View {
            moved: Some(900),
            ..View::of(1)
        });
        let reads = runtime().block_on(async {
            [
                changing.read(&peer).await,
                moving.read(&from_port(1000)).await,
            ]
        });
        assert_eq!(
            (
                reads.clone(),
                reads.map(
                    |read| reading(read, &Warned::default(), UNPROBED, || Ok::<_, ()>(
                        terminals()
                    ))
                )
            ),
            (
                [
                    PeerRead::Retry(Refused::Changed("it moved").to_string()),
                    PeerRead::Retry(Refused::HolderChanged.to_string()),
                ],
                [Ok(Reading::Raced), Ok(Reading::Raced)]
            )
        );
    }

    #[test]
    fn reads_a_tcp_caller_as_its_holders_say_only_when_they_all_agree() {
        let under = |at: i32| chain(at, at, &[100, 10, 1]);
        let held = |peers: Vec<Peer>| {
            reading(PeerRead::Held(peers), &Warned::default(), UNPROBED, || {
                Ok::<_, ()>(terminals())
            })
        };
        assert_eq!(
            [
                held(vec![under(150), under(151)]),
                held(vec![under(150), chain(950, 950, &[1])]),
                held(vec![]),
            ],
            [
                Ok(agent(150, By::Ancestry)),
                Ok(Reading::Refused(
                    "the processes holding the caller's socket read as different callers"
                        .to_owned()
                )),
                Ok(Reading::Refused(
                    "no process holds the caller's socket".to_owned()
                )),
            ]
        );
    }

    /// What sshd forwards comes from another computer, whoever sent it there, so a caller its own
    /// process holds the socket of is one nobody was seen to be. A browser on this computer, and a
    /// command run over ssh, which has sshd above it, are the human's.
    #[test]
    fn takes_a_tcp_caller_whose_socket_sshd_itself_holds_for_nobody_seen() {
        let outside = |name: &str, at: i32| named(name, chain(at, at, &[1]));
        let under_sshd = Peer {
            names: vec!["sshd-session".to_owned(), "sshd".to_owned(), String::new()],
            ..named("curl", chain(950, 950, &[940, 930, 1]))
        };
        let held = |peers: Vec<Peer>| {
            reading(PeerRead::Held(peers), &Warned::default(), UNPROBED, || {
                Ok::<_, ()>(terminals())
            })
            .unwrap()
        };
        assert_eq!(
            [
                held(vec![outside("sshd", 950)]),
                held(vec![outside("sshd-session", 950)]),
                held(vec![outside("zsh", 951), outside("sshd-session", 950)]),
                held(vec![named("sshd", withheld(chain(950, 950, &[1])))]),
                held(vec![named("sshd", chain(350, 350, &[300, 10, 1]))]),
            ],
            [const { Reading::Unheld }; 5]
        );
        assert_eq!(
            [
                held(vec![under_sshd]),
                held(vec![outside("firefox", 950)]),
                held(vec![outside("ssh", 950)]),
                held(vec![outside("socat", 950)]),
            ],
            [const { Reading::Outside }; 4]
        );
    }

    /// A name costs the human's rights alone: an agent's process by any name is that agent's, and a
    /// caller refused for another reason is refused for it.
    #[test]
    fn reads_every_caller_but_the_humans_the_same_when_its_process_is_named_sshd() {
        let lines = || {
            [
                chain(150, 150, &[100, 10, 1]),
                chain(150, 100, &[1]),
                via(900, chain(950, 950, &[900, 1])),
                chain(15, 15, &[10, 1]),
            ]
        };
        let read = |read: PeerRead| {
            reading(read, &Warned::default(), UNPROBED, || {
                Ok::<_, ()>(terminals())
            })
            .unwrap()
        };
        for (plain, sshd) in lines()
            .into_iter()
            .zip(lines().map(|line| named("sshd", line)))
        {
            let expected = reading_of(&plain, &terminals(), UNPROBED);
            assert_eq!(
                [
                    read(PeerRead::Held(vec![sshd.clone()])),
                    read(PeerRead::Read(sshd)),
                ],
                [expected.clone(), expected]
            );
        }
        let beside_an_agents = PeerRead::Held(vec![
            named("sshd", chain(950, 950, &[1])),
            chain(150, 150, &[100, 10, 1]),
        ]);
        assert!(matches!(read(beside_an_agents), Reading::Refused(_)));
    }

    /// The socket pairs nobody, so what sshd forwards to it is refused, and told which way to go. A
    /// command run over ssh, as `bazhen remote app` is, calls by itself and is the human's.
    #[test]
    fn refuses_sshd_itself_on_the_socket_and_takes_a_command_under_it_for_the_humans() {
        let read = |peer: Peer| {
            reading(PeerRead::Read(peer), &Warned::default(), UNPROBED, || {
                Ok::<_, ()>(terminals())
            })
            .unwrap()
        };
        let command = Peer {
            names: vec!["sshd-session".to_owned(), "sshd".to_owned(), String::new()],
            ..named("bazhen", chain(950, 950, &[940, 930, 1]))
        };
        assert_eq!(
            [
                read(named("sshd-session", chain(940, 940, &[930, 1]))),
                read(named("sshd", withheld(chain(940, 940, &[930, 1])))),
                read(command),
            ],
            [
                Reading::Refused(FORWARDED_SOCKET.to_owned()),
                Reading::Refused(FORWARDED_SOCKET.to_owned()),
                Reading::Outside,
            ]
        );
    }

    /// Where no process holding a caller's socket can be read, each that may hold it unseen, one
    /// whose descriptors are hidden and one holding an `io_uring`, is read, and found again by a
    /// second pass; the caller is the human's only as a credential says, and refused where one
    /// of them is an agent's.
    #[test]
    fn reads_each_process_that_may_hold_an_unheld_socket_and_refuses_it_where_one_is_an_agents() {
        let reads = runtime().block_on(async {
            let mut reads = Vec::new();
            for view in [
                View::of(1).unheld(vec![vec![960]], vec![961]),
                View::of(1).unheld(vec![vec![960]], vec![950]),
                View::of(1).unheld(vec![], vec![]),
            ] {
                reads.push(tcp_readers(view).0.read(&from_port(1000)).await);
            }
            reads
        });
        let outside = |at: i32| chain(at, at, &[1]);
        assert_eq!(
            reads
                .iter()
                .map(
                    |read| reading(read.clone(), &Warned::default(), UNPROBED, || Ok::<_, ()>(
                        terminals()
                    ))
                )
                .collect::<Vec<_>>(),
            [
                Ok(Reading::Unheld),
                Ok(Reading::Refused(format!(
                    "no process holding the caller's socket can be read, and pid 950, which may \
                     hold it, is agent {AGENT}'s: {}",
                    How {
                        pid: 950,
                        by: By::Ancestry
                    }
                    .of(&id(AGENT))
                ))),
                Ok(Reading::Unheld),
            ]
        );
        assert_eq!(
            reads[..2],
            [
                PeerRead::Unheld(vec![outside(960), outside(961)]),
                PeerRead::Unheld(vec![outside(960), chain(950, 950, &[100, 10, 1])]),
            ]
        );
    }

    /// What each caller from port 1000 on, as many as `callers`, is read as through `view`, all at
    /// once on a paused clock, and how many passes that took.
    fn reads_through(view: View, callers: u16) -> (Vec<PeerRead>, usize) {
        let view = Arc::new(view);
        let (peers, _) = tcp_readers_of(Arc::clone(&view));
        let mut reads: Vec<(u16, PeerRead)> = paused().block_on(async {
            let mut reads = tokio::task::JoinSet::new();
            for port in (1000..).take(callers.into()) {
                let peers = peers.clone();
                reads.spawn(async move { (port, peers.read(&from_port(port)).await) });
            }
            reads.join_all().await
        });
        reads.sort_by_key(|(port, _)| *port);
        (
            reads.into_iter().map(|(_, read)| read).collect(),
            view.passes.load(Ordering::SeqCst),
        )
    }

    fn holders_changed() -> PeerRead {
        PeerRead::Retry(
            Refused::Changed(
                "the processes that may hold the caller's socket changed while they were read",
            )
            .to_string(),
        )
    }

    /// Processes come and go beside a caller that no readable process holds, as a build's do: one
    /// more by the second pass, one gone by it, one started again under its pid, and one that went
    /// while it was read. None is a reason to refuse the caller, who is read again.
    #[test]
    fn reads_a_caller_again_when_the_processes_that_may_hold_its_socket_change() {
        let outside = |at: i32| chain(at, at, &[1]);
        assert_eq!(
            [
                View::of(1).unheld(vec![vec![960], vec![960, 962]], vec![]),
                View::of(1).unheld(vec![vec![960, 962], vec![960]], vec![]),
                View {
                    restarted: Some(960),
                    ..View::of(1).unheld(vec![vec![960]], vec![])
                },
                View::of(1).unheld(vec![vec![960, 951], vec![960]], vec![]),
            ]
            .map(|view| reads_through(view, 1)),
            [
                (vec![PeerRead::Unheld(vec![outside(960), outside(962)])], 4),
                (vec![PeerRead::Unheld(vec![outside(960), outside(962)])], 4),
                (vec![PeerRead::Unheld(vec![outside(960)])], 4),
                (vec![PeerRead::Unheld(vec![outside(960)])], 3),
            ]
        );
    }

    /// Each reading made again judges every process it finds from the start: an agent's that shows
    /// up by then refuses the caller, as it would have in the first.
    #[test]
    fn refuses_a_caller_read_again_where_one_that_may_hold_its_socket_by_then_is_an_agents() {
        let (mut reads, _) = reads_through(
            View::of(1).unheld(vec![vec![960], vec![960, 950]], vec![]),
            1,
        );
        let judged = reading(reads.remove(0), &Warned::default(), UNPROBED, || {
            Ok::<_, ()>(terminals())
        });
        assert_eq!(
            judged,
            Ok(Reading::Refused(format!(
                "no process holding the caller's socket can be read, and pid 950, which may hold \
                 it, is agent {AGENT}'s: {}",
                How {
                    pid: 950,
                    by: By::Ancestry
                }
                .of(&id(AGENT))
            )))
        );
    }

    /// An agent's process that might have held the caller's socket in a reading that raced may have
    /// sent the request, so the caller is refused though it is gone by the next: listed after one
    /// that went while it was read, beside one the pass itself found going, or found by the second
    /// pass alone, whether that pass raced or not.
    #[test]
    fn refuses_a_caller_by_an_agents_process_that_only_a_reading_that_raced_found() {
        let agents = Err(format!(
            "no process holding the caller's socket can be read, and pid 950, which may hold it, \
             is agent {AGENT}'s: {}",
            How {
                pid: 950,
                by: By::Ancestry
            }
            .of(&id(AGENT))
        ));
        let went = |hidden| View {
            went: Some(953),
            ..View::of(1).unheld(hidden, vec![])
        };
        let judged = [
            went(vec![vec![951, 950], vec![960]]),
            went(vec![vec![953, 950], vec![960]]),
            went(vec![vec![960], vec![960, 950], vec![960]]),
            went(vec![vec![960], vec![953, 960, 950], vec![960]]),
            went(vec![vec![951, 960], vec![960]]),
        ]
        .map(|view| {
            let (mut reads, _) = reads_through(view, 1);
            let read = reads.remove(0);
            match reading(read, &Warned::default(), UNPROBED, || {
                Ok::<_, ()>(terminals())
            }) {
                Ok(Reading::Refused(why)) => Err(why),
                other => Ok(other),
            }
        });
        assert_eq!(
            judged,
            [
                agents.clone(),
                agents.clone(),
                agents.clone(),
                agents,
                Ok(Ok(Reading::Unheld))
            ]
        );
    }

    /// One that can't be read for sure refuses the caller at once, though one before it raced.
    #[test]
    fn refuses_a_caller_by_one_that_cant_be_read_for_sure_listed_after_one_that_raced() {
        assert_eq!(
            reads_through(
                View::of(1).unheld(vec![vec![951, 952], vec![960]], vec![]),
                1
            ),
            (
                vec![PeerRead::Unread(
                    Refused::Unreadable(io::ErrorKind::PermissionDenied.into()).to_string()
                )],
                1
            )
        );
    }

    /// A request given up on between two readings leaves its turn free and is read no more.
    #[test]
    fn reads_a_caller_given_up_on_between_readings_no_more() {
        let view = Arc::new(View {
            churning: true,
            ..View::of(1).unheld(vec![vec![960]], vec![])
        });
        let (peers, _) = tcp_readers_of(Arc::clone(&view));
        let (between, after) = paused().block_on(async {
            let socket = from_port(1000);
            let mut read = Box::pin(peers.read(&socket));
            let given_up = tokio::time::timeout(FIRST_AGAIN / 2, &mut read).await;
            assert_eq!(given_up.ok(), None);
            let between = peers.tcp_turns.available_permits();
            drop(read);
            tokio::time::sleep(READ).await;
            (between, peers.tcp_turns.available_permits())
        });
        assert_eq!(
            (between, after, view.passes.load(Ordering::SeqCst)),
            (MAX_READING, MAX_READING, 2)
        );
    }

    /// Where no candidate is read, as on macOS, a race is said at once: here the daemon's end of
    /// the connection isn't the one it accepted.
    #[test]
    fn never_reads_a_caller_again_where_no_candidate_is_read() {
        let at = |port| SocketAddr::from(([127, 0, 0, 1], port));
        let tcp = |id, local, remote| {
            Open::Tcp(tcp::TcpSocket {
                id,
                local: at(local),
                remote: at(remote),
                state: 4,
            })
        };
        let peers = by_pair(vec![
            (1, Some(vec![tcp(60, 7900, 1000)])),
            (901, Some(vec![tcp(40, 1000, 7900)])),
            (902, None),
        ]);
        let socket = PeerSocket::tcp(Ok(at(1000)), Ok(at(7900)), Ok(Some(61)));
        let read = paused().block_on(async {
            let asked = tokio::time::Instant::now();
            (peers.read(&socket).await, asked.elapsed())
        });
        assert_eq!(
            read,
            (
                PeerRead::Retry(
                    Refused::Changed(
                        "the daemon's end of the caller's connection isn't the one it accepted"
                    )
                    .to_string()
                ),
                Duration::ZERO
            )
        );
    }

    /// The processes that may hold a caller's socket changing in every pass until the deadline:
    /// the caller is told to try again, with why, having cost no more than 16 readings.
    #[test]
    fn tells_the_caller_to_try_again_when_the_processes_that_may_hold_its_socket_never_settle() {
        let view = View {
            churning: true,
            ..View::of(1).unheld(vec![vec![960]], vec![])
        };
        assert_eq!(reads_through(view, 1), (vec![holders_changed()], 32));
    }

    /// Eight callers read again and again give their turns up between readings, so a ninth is
    /// read while they wait rather than once they are given up on.
    #[test]
    fn reads_another_caller_while_as_many_as_have_turns_are_read_again() {
        let mut view = View::of(MAX_READING + 1);
        view.holders.drain(..MAX_READING);
        view.churning = true;
        let (peers, _) = tcp_readers(view);
        let (ninth, soon, reads) = paused().block_on(async {
            let mut reads = tokio::task::JoinSet::new();
            for port in (1000..).take(MAX_READING) {
                let peers = peers.clone();
                reads.spawn(async move { peers.read(&from_port(port)).await });
            }
            until(|| peers.tcp_turns.available_permits() == 0).await;
            let asked = tokio::time::Instant::now();
            let ninth = peers.read(&from_port(1008)).await;
            (ninth, asked.elapsed() < LAST_AGAIN, reads.join_all().await)
        });
        assert_eq!(
            (ninth, soon, reads),
            (
                PeerRead::Held(vec![chain(908, 908, &[1])]),
                true,
                vec![holders_changed(); MAX_READING]
            )
        );
    }

    /// A caller once found held by a process that can be read, whether in the first pass or the
    /// second, is never read again as one that none can be read for: that process may have sent
    /// the request, and gone since.
    #[test]
    fn never_reads_a_caller_again_once_a_process_that_can_be_read_was_found_holding_its_socket() {
        assert_eq!(
            [
                View {
                    moved: Some(900),
                    fleeting: true,
                    hidden: vec![vec![960]],
                    ..View::of(1)
                },
                View {
                    late: Some(961),
                    ..View::of(1).unheld(vec![vec![960]], vec![])
                },
            ]
            .map(|view| reads_through(view, 1)),
            [
                (vec![PeerRead::Retry(Refused::HolderChanged.to_string())], 1),
                (vec![holders_changed()], 2),
            ]
        );
    }

    /// A caller first found held by none that can be read, then in a later reading by one that can,
    /// had its socket handed there: whoever holds it by then didn't send the request.
    #[test]
    fn never_takes_a_caller_for_a_process_its_socket_was_handed_to_between_readings() {
        let view = View {
            handed: Some(961),
            ..View::of(1).unheld(vec![vec![960], vec![960, 962]], vec![])
        };
        assert_eq!(
            reads_through(view, 1),
            (vec![PeerRead::Retry(Refused::HolderChanged.to_string())], 3)
        );
    }

    /// Another socket at the caller's end is another connection's: found before the second pass,
    /// after it, or by a reading made again, it says nothing of the caller, who is told to try
    /// again and isn't read by it.
    #[test]
    fn never_reads_a_caller_by_another_socket_that_took_its_end() {
        let from = |renumbered, hidden| View {
            renumbered: Some(renumbered),
            ..View::of(1).unheld(hidden, vec![])
        };
        let socket = vec![PeerRead::Retry(
            Refused::Changed("the caller's socket changed while it was read").to_string(),
        )];
        assert_eq!(
            [
                from(1, vec![vec![960]]),
                from(2, vec![vec![960]]),
                from(2, vec![vec![960], vec![960, 962]]),
            ]
            .map(|view| reads_through(view, 1)),
            [(socket.clone(), 1), (socket.clone(), 2), (socket, 2)]
        );
    }

    /// One that may hold the socket unseen with a process on its line that can't be read, as
    /// another user's ancestor is, can't be read for sure however often it is asked: refused,
    /// not told to try again.
    #[test]
    fn refuses_a_caller_whose_socket_may_be_held_by_one_with_a_line_that_cant_be_read() {
        let read = runtime().block_on(async {
            tcp_readers(View::of(1).unheld(vec![vec![960, 952]], Vec::new()))
                .0
                .read(&from_port(1000))
                .await
        });
        let why = Refused::Unreadable(io::ErrorKind::PermissionDenied.into()).to_string();
        assert_eq!(
            (
                read.clone(),
                reading(read, &Warned::default(), UNPROBED, || Ok::<_, ()>(
                    terminals()
                ))
            ),
            (
                PeerRead::Unread(why.clone()),
                Ok(Reading::Refused(format!(
                    "the caller's process can't be read for sure: {why}"
                )))
            )
        );
    }

    #[test]
    fn says_why_it_read_nobody_when_a_reading_refuses_or_panics_or_the_socket_wasnt_kept() {
        let (peer, _theirs) = socket();
        let refusing = Peers::with(READ, |_, _| Err(Refused::Foreign { uid: 7 }));
        let panicking = Peers::with(READ, |_, _| panic!("lost"));
        let unkept = PeerSocket {
            end: End::Unreadable("no descriptor".to_owned()),
            accepted: 0,
            named: None,
        };
        runtime().block_on(async {
            assert_eq!(
                [
                    refusing.read(&peer).await,
                    panicking.read(&peer).await,
                    refusing.read(&unkept).await,
                ],
                [
                    PeerRead::Unread("the caller runs as uid 7, another user".into()),
                    PeerRead::Unread("the reader panicked".into()),
                    PeerRead::Unread("no descriptor".into()),
                ]
            );
        });
    }

    #[test]
    fn reads_this_process_at_the_other_end_of_its_own_socket_pair() {
        let (peer, _theirs) = socket();
        let read = runtime().block_on(Peers::default().read(&peer));
        let PeerRead::Read(read) = read else {
            panic!("{read:?}");
        };
        assert_eq!(
            [read.pid, read.ancestors[0]],
            [
                rustix::process::getpid(),
                rustix::process::getppid().unwrap()
            ]
        );
    }

    /// The process the connection was accepted from, not one it was handed to after: on macOS the
    /// kernel names the child once it writes to its end, and the child ran before the connection
    /// was accepted, so only the connector pinned at accept tells them apart.
    #[test]
    fn reads_a_call_as_the_process_it_was_accepted_from_though_its_end_was_handed_on() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let mut child = std::process::Command::new("sh")
            .args(["-c", "read _; printf x; read _"])
            .stdin(std::process::Stdio::piped())
            .stdout(OwnedFd::from(theirs))
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let peer = PeerSocket::accepted_now(ours.as_fd());
        std::io::Write::write_all(&mut stdin, b"\n").unwrap();
        std::io::Read::read_exact(&mut (&ours), &mut [0u8]).unwrap();
        let read = runtime().block_on(Peers::default().read(&peer));
        drop(stdin);
        child.wait().unwrap();
        let PeerRead::Read(read) = read else {
            panic!("{read:?}");
        };
        assert_eq!(read.pid, rustix::process::getpid());
    }

    /// A connection whose peer started after it was accepted may be read for sure if made again,
    /// as a pin read late on a busy host may: told to try again, wherever the connector is pinned
    /// and wherever it isn't.
    #[test]
    fn tells_a_caller_whose_reading_raced_at_the_accept_to_try_again() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let before_this_process = 0;
        let peer = PeerSocket::accepted_at(ours.as_fd(), before_this_process);
        let read = runtime().block_on(Peers::default().read(&peer));
        assert!(matches!(read, PeerRead::Retry(_)), "{read:?}");
    }

    #[test]
    fn reads_a_locator_s_pids_past_a_key_named_like_serde_json_raw_value() {
        let token = serde_json::to_string("$serde_json::private::RawValue").unwrap();
        let beside = format!(r#"{{{token}:"[","childPid":42,"holderPid":43}}"#);
        assert_eq!(pids_of(&beside), (Some(42), Some(43)), "{beside}");
        let wrapped = format!(r#"{{{token}:"{{\"childPid\":42,\"holderPid\":43}}"}}"#);
        assert_eq!(pids_of(&wrapped), (None, None), "{wrapped}");
    }
}
