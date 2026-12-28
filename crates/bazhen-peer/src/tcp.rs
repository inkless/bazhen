//! Who is at the other end of a loopback TCP connection, which carries no peer credentials: the
//! processes that hold the caller's socket. Linux's `/proc/net/tcp` and `tcp6` say which socket
//! is the caller's end, and each process's `/proc/<pid>/fd` which sockets it holds. Each holder is
//! then read as `of_pid` reads a Unix socket's peer.
//!
//! A holder of the socket is found only among this user's processes whose descriptors can be read.
//! One the scan can't read is kept as a candidate, by its pid and its start, not guessed at: with
//! no readable holder the caller is refused unless every candidate reads as the human, and with
//! one, an unreadable process can hold the socket only by inheriting it from a holder, which keeps
//! it on that holder's line, or by being handed it by one that cooperates. A process holding an
//! `io_uring` is a candidate too, since it may hold a socket in its ring with no descriptor left.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use rustix::process::Pid;

use bazhen_holder::start_time;
use bazhen_pid::listener::socket_inode;

use crate::{MAX_HOLDERS, Peer, Refused};

/// The kernel's `TCP_TIME_WAIT`: a closed connection's leftover, which no process holds.
pub const TIME_WAIT: u8 = 0x06;

/// One socket as a `/proc/net/tcp` or `tcp6` line lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub state: u8,
    pub uid: u32,
    /// 0 for a socket no process holds any more.
    pub inode: u64,
}

impl Row {
    /// Whether a process may hold it.
    fn live(&self) -> bool {
        self.state != TIME_WAIT && self.inode != 0
    }
}

/// One line of `/proc/net/tcp` or `tcp6`, or `None` for the heading or anything else that isn't a
/// socket's line. Each address is the kernel's `%08X` of each 32-bit word of it as the host stores
/// it, so its bytes are each word's in native order, then `:` and the port in hex.
pub fn row(line: &str) -> Option<Row> {
    let mut fields = line.split_ascii_whitespace();
    let slot = fields.next()?;
    slot.strip_suffix(':')?.parse::<u32>().ok()?;
    let local = address(fields.next()?)?;
    let remote = address(fields.next()?)?;
    let state = hex_exact(fields.next()?, 2).and_then(|s| u8::try_from(s).ok())?;
    // tx_queue:rx_queue, tr:tm->when, retrnsmt
    let mut fields = fields.skip(3);
    let uid = decimal(fields.next()?)?;
    let _timeout = fields.next()?;
    let inode = decimal(fields.next()?)?;
    Some(Row {
        local,
        remote,
        state,
        uid,
        inode,
    })
}

fn decimal<T: std::str::FromStr>(text: &str) -> Option<T> {
    text.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| text.parse().ok())
        .flatten()
}

/// `text` as hex of exactly `digits` digits.
fn hex_exact(text: &str, digits: usize) -> Option<u32> {
    (text.len() == digits && text.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(text, 16).ok())
        .flatten()
}

fn address(text: &str) -> Option<SocketAddr> {
    let (host, port) = text.split_once(':')?;
    let port = u16::try_from(hex_exact(port, 4)?).ok()?;
    let mut bytes = [0u8; 16];
    let words = host.len() / 8;
    if host.len() % 8 != 0 || !matches!(words, 1 | 4) {
        return None;
    }
    for (at, chunk) in bytes
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .take(words)
        .enumerate()
    {
        let word = host.get(at * 8..at * 8 + 8)?;
        *chunk = hex_exact(word, 8)?.to_ne_bytes();
    }
    let ip = match (words, bytes) {
        (1, [a, b, c, d, ..]) => IpAddr::V4(Ipv4Addr::new(a, b, c, d)),
        _ => IpAddr::V6(Ipv6Addr::from(bytes)),
    };
    Some(SocketAddr::new(ip, port))
}

/// `address` with an IPv4-mapped IPv6 address as the IPv4 address it maps, as a dual-stack socket
/// connected to an IPv4 listener is listed in `tcp6`.
fn unmapped(address: SocketAddr) -> SocketAddr {
    match address.ip() {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(address, |v4| {
            SocketAddr::new(IpAddr::V4(v4), address.port())
        }),
        IpAddr::V4(_) => address,
    }
}

/// What the tables say of the caller's end of a connection the daemon accepted from `client` on
/// `server`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// The one socket a process may hold: its owner and inode.
    Live { uid: u32, inode: u64 },
    /// None a process holds: the caller has closed it, or it isn't on this host's loopback.
    Gone,
    /// More than one socket: the tables were read while they changed, or don't say which.
    Ambiguous,
}

/// The caller's end among `rows`, from every table: each row whose local address is `client` and
/// whose remote is `server`, either written as IPv4 or as IPv4-mapped IPv6. A row in `TIME_WAIT`
/// or of inode 0 is a leftover no process holds, and doesn't count.
///
/// Rows are counted as sockets, by owner and inode: Linux can list a socket twice in one read of
/// its tables, when sockets come and go between the reader's `read` calls. Two live sockets share
/// an inode only once the 32-bit counter it is drawn from has wrapped, after 2^32 allocations.
pub fn end_of(rows: impl IntoIterator<Item = Row>, client: SocketAddr, server: SocketAddr) -> End {
    let (client, server) = (unmapped(client), unmapped(server));
    let mut live = rows.into_iter().filter(|row| {
        row.live() && unmapped(row.local) == client && unmapped(row.remote) == server
    });
    let Some(first) = live.next() else {
        return End::Gone;
    };
    if live.any(|row| (row.uid, row.inode) != (first.uid, first.inode)) {
        return End::Ambiguous;
    }
    End::Live {
        uid: first.uid,
        inode: first.inode,
    }
}

/// One TCP socket as macOS's `proc_pidfdinfo(PROC_PIDFDSOCKETINFO)` describes it in a `struct
/// socket_fdinfo` (XNU `bsd/sys/proc_info.h`). `id` is its control block's generation count, which
/// XNU draws from a counter as each one is allocated and again as it is torn down, so no other
/// socket of the boot shows it, and the same socket shows it in every process holding it.
/// `state` is XNU's `TSI_S_*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpSocket {
    pub id: u64,
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub state: u8,
}

/// `sizeof(struct socket_fdinfo)`, and where `socket_ends` reads each field of it: the same on
/// arm64 and `x86_64` macOS. A size other than this one is refused rather than read as the wrong
/// layout.
pub const SOCKET_FDINFO_SIZE: usize = 792;
const PROTOCOL_AT: usize = 180;
const FAMILY_AT: usize = 184;
const KIND_AT: usize = 256;
const FOREIGN_PORT_AT: usize = 264;
const LOCAL_PORT_AT: usize = 268;
const GENERATION_AT: usize = 272;
const VFLAG_AT: usize = 288;
const FOREIGN_ADDRESS_AT: usize = 296;
const LOCAL_ADDRESS_AT: usize = 312;
const STATE_AT: usize = 344;
/// Where an IPv4 address sits in the 16 bytes of `insi_faddr` and `insi_laddr`: after 12 of pad.
const V4_IN_ADDRESS: usize = 12;

const SOCKINFO_TCP: i32 = 2;
const IPPROTO_TCP: i32 = 6;
const AF_INET: i32 = 2;
/// macOS's, not Linux's 10.
const AF_INET6: i32 = 30;
const INI_IPV4: u8 = 0x1;
const INI_IPV6: u8 = 0x2;
/// XNU's `TSI_S_TIME_WAIT`, the last state before `TSI_S_RESERVED`.
pub const MAC_TIME_WAIT: u8 = 10;
/// XNU's `TSI_S_CLOSED`.
const MAC_CLOSED: i32 = 0;

/// A `socket_fdinfo` that can't be the layout `socket_ends` reads, or says what no TCP socket's
/// does: the process it came from can't be read for sure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a socket's description isn't one this build can read")]
pub struct Malformed;

/// The TCP socket a `socket_fdinfo` describes, `None` for a socket that isn't TCP, as one whose
/// control block has gone no longer is. A TCP socket closing as it is read, its control block torn
/// down while a descriptor still names it, holds no connection either: libproc describes it as TCP
/// of either family with no family flag and state `CLOSED`. Ports are in network order, each in an
/// `int`; the rest in the host's. A socket flagged both IPv4 and IPv6, as XNU flags a dual-stack
/// one connected to an IPv4 address, is read as IPv4.
///
/// # Errors
///
/// `Malformed` for another size; for a TCP socket of a family other than IPv4 or IPv6, a protocol
/// other than TCP, no family flag with a state other than `CLOSED`, a flag of other bits alone,
/// IPv6 alone for an IPv4 socket, a state past `MAC_TIME_WAIT`, a port past 16 bits, or a
/// generation count of 0, which no control block is given.
pub fn socket_ends(info: &[u8]) -> Result<Option<TcpSocket>, Malformed> {
    if info.len() != SOCKET_FDINFO_SIZE {
        return Err(Malformed);
    }
    if int_at(info, KIND_AT) != Some(SOCKINFO_TCP) {
        return Ok(None);
    }
    if let Some(socket) = tcp_socket(info) {
        return Ok(Some(socket));
    }
    let torn_down = int_at(info, PROTOCOL_AT) == Some(IPPROTO_TCP)
        && matches!(int_at(info, FAMILY_AT), Some(AF_INET | AF_INET6))
        && info.get(VFLAG_AT) == Some(&0)
        && int_at(info, STATE_AT) == Some(MAC_CLOSED);
    if torn_down { Ok(None) } else { Err(Malformed) }
}

/// The TCP socket `info` describes, of the right size and kind, or `None` where it says what none
/// does.
fn tcp_socket(info: &[u8]) -> Option<TcpSocket> {
    let family = int_at(info, FAMILY_AT)?;
    (int_at(info, PROTOCOL_AT)? == IPPROTO_TCP).then_some(())?;
    let vflag = *info.get(VFLAG_AT)?;
    let v4 = match (family, vflag & INI_IPV4 != 0, vflag & INI_IPV6 != 0) {
        (AF_INET | AF_INET6, true, _) => true,
        (AF_INET6, false, true) => false,
        _ => return None,
    };
    let address = |at: usize| -> Option<IpAddr> {
        if v4 {
            let v4 = bytes_at::<4>(info, at + V4_IN_ADDRESS)?;
            Some(IpAddr::V4(Ipv4Addr::from(v4)))
        } else {
            Some(IpAddr::V6(Ipv6Addr::from(bytes_at::<16>(info, at)?)))
        }
    };
    let port = |at: usize| u16::try_from(int_at(info, at)?).ok().map(u16::from_be);
    let state = u8::try_from(int_at(info, STATE_AT)?)
        .ok()
        .filter(|&state| state <= MAC_TIME_WAIT)?;
    let id = u64::from_ne_bytes(bytes_at(info, GENERATION_AT)?);
    (id != 0).then_some(())?;
    Some(TcpSocket {
        id,
        local: SocketAddr::new(address(LOCAL_ADDRESS_AT)?, port(LOCAL_PORT_AT)?),
        remote: SocketAddr::new(address(FOREIGN_ADDRESS_AT)?, port(FOREIGN_PORT_AT)?),
        state,
    })
}

fn bytes_at<const N: usize>(info: &[u8], at: usize) -> Option<[u8; N]> {
    info.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn int_at(info: &[u8], at: usize) -> Option<i32> {
    bytes_at(info, at).map(i32::from_ne_bytes)
}

/// What one descriptor is, as far as finding a socket's holders goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Open {
    /// A socket, by its inode, as Linux's `/proc/<pid>/fd` links name one.
    Socket(u64),
    /// A TCP socket with its ends, as macOS's `socket_fdinfo` describes one.
    Tcp(TcpSocket),
    /// An `io_uring`, which may hold a socket in its ring with no descriptor left.
    IoUring,
    Other,
}

impl Open {
    /// The socket it is, by an id no other socket shares while it lives: its inode, or its control
    /// block's generation count.
    #[must_use]
    pub fn id(&self) -> Option<u64> {
        match self {
            Self::Socket(inode) => Some(*inode),
            Self::Tcp(socket) => Some(socket.id),
            Self::IoUring | Self::Other => None,
        }
    }
}

/// What a `/proc/<pid>/fd/<n>` link says a descriptor is.
#[must_use]
pub fn open_of_link(link: &[u8]) -> Open {
    if link == IO_URING {
        Open::IoUring
    } else {
        socket_inode(link).map_or(Open::Other, Open::Socket)
    }
}

/// What the lookup reads of the OS's processes, so a test can stand in for it.
pub trait ProcView {
    /// The text of `/proc/net/tcp`, then `tcp6`; `None` where the OS lists no such table, and the
    /// pass over the processes finds the caller's end itself, by its addresses.
    ///
    /// # Errors
    ///
    /// When a table can't be read.
    fn tables(&self) -> io::Result<Option<Vec<String>>>;
    /// This user's processes.
    ///
    /// # Errors
    ///
    /// When they can't be listed.
    fn processes(&self) -> io::Result<Vec<Pid>>;
    /// Each of `pid`'s descriptors with what it is.
    ///
    /// # Errors
    ///
    /// When `pid`'s descriptors can't be read for sure, or it has gone (`gone`).
    fn descriptors(&self, pid: Pid) -> io::Result<Vec<(u32, Open)>>;
    /// Whether `error`, from reading a process's descriptors, says it has gone, so it holds
    /// nothing: any other error leaves it unreadable.
    fn gone(&self, error: &io::Error) -> bool;
    /// What `pid`'s descriptor `fd` is now.
    ///
    /// # Errors
    ///
    /// When it can't be read, or is closed.
    fn descriptor(&self, pid: Pid, fd: u32) -> io::Result<Open>;
    /// What the scan makes of `pid`, whose descriptors it couldn't read, or that holds an
    /// `io_uring`.
    fn unseen(&self, pid: Pid) -> Unseen;
}

/// What Linux's `/proc` says of a process the scan couldn't read, for `unseen_in`.
pub trait Stats {
    /// `pid`'s `/proc/<pid>/stat` line, which the kernel shows even for a process whose
    /// descriptors it hides.
    ///
    /// # Errors
    ///
    /// When it can't be read; `NotFound` for a process that has gone.
    fn stat(&self, pid: Pid) -> io::Result<Vec<u8>>;
    /// The threads `/proc/<pid>/task` lists of `pid`.
    ///
    /// # Errors
    ///
    /// When they can't be listed.
    fn tasks(&self, pid: Pid) -> io::Result<Vec<Pid>>;
}

/// The inode of the caller's end of a connection the daemon accepted from `client` on `server`, as
/// `view`'s tables list it, owned by `uid`; `None` where `view` lists no tables, and the pass finds
/// the end (`end_in`).
///
/// # Errors
///
/// `NoEnd`, `Ambiguous`, `Foreign` for a socket of another user, `Unreadable` for a table.
pub fn end(
    view: &(impl ProcView + ?Sized),
    client: SocketAddr,
    server: SocketAddr,
    uid: u32,
) -> Result<Option<u64>, Refused> {
    let Some(tables) = view.tables()? else {
        return Ok(None);
    };
    let rows = tables
        .iter()
        .flat_map(|table| table.lines())
        .filter_map(row);
    match end_of(rows, client, server) {
        End::Live { uid: theirs, .. } if theirs != uid => Err(Refused::Foreign { uid: theirs }),
        End::Live { inode, .. } => Ok(Some(inode)),
        End::Gone => Err(Refused::NoEnd),
        End::Ambiguous => Err(Refused::Ambiguous),
    }
}

/// One process's descriptor of a socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holder {
    pub pid: Pid,
    pub fd: u32,
}

/// A process that may hold a socket no descriptor of a readable process links to: one whose
/// descriptors can't be read, or one holding an `io_uring`. Its start, in clock ticks since boot as
/// its `stat` said when the scan read it, pins it: a process that took its pid since shows another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub pid: Pid,
    pub started: u64,
}

/// What a descriptor of an `io_uring` links to.
pub const IO_URING: &[u8] = b"anon_inode:[io_uring]";

/// What one pass over this user's processes found: who holds each socket asked of it, the
/// candidates that may hold one unseen, and whether a process changed while it was read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    held: BTreeMap<u64, Vec<Holder>>,
    /// Each TCP socket from a caller's address to the daemon's, by its pair: its id and state.
    callers: BTreeMap<(SocketAddr, SocketAddr), BTreeMap<u64, u8>>,
    /// Each TCP socket from the daemon's address to a caller's, by the caller's pair.
    daemons: BTreeMap<(SocketAddr, SocketAddr), BTreeMap<u64, u8>>,
    candidates: Vec<Candidate>,
    raced: bool,
}

/// What a pass looks for: each socket by its inode, where the tables named it, and each caller's
/// connection by its `(client, server)` pair, where the pass finds its end itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    inodes: BTreeSet<u64>,
    pairs: BTreeSet<(SocketAddr, SocketAddr)>,
}

impl Wanted {
    /// The socket of inode `inode`.
    pub fn inode(&mut self, inode: u64) {
        self.inodes.insert(inode);
    }

    /// The caller's end of the connection from `client` to the daemon's `server`.
    pub fn pair(&mut self, client: SocketAddr, server: SocketAddr) {
        self.pairs.insert((unmapped(client), unmapped(server)));
    }
}

/// What the scan makes of a process whose descriptors it couldn't read, or that holds an `io_uring`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unseen {
    /// A candidate, pinned by its start.
    Candidate(Candidate),
    /// A zombie whose every thread has exited, which holds no descriptor at all.
    Exited,
    /// One that changed, or went, while it was read.
    Raced,
}

/// What `pid` is, as `view` reads it. A zombie is one that holds nothing only once its `stat` says
/// so with one thread, its `task` lists itself alone, and its `stat` says so again with the same
/// start: a zombie leader whose other threads run shares their descriptors. Any other reading of a
/// zombie, or of a process that goes, is a race.
pub fn unseen_in(view: &(impl Stats + ?Sized), pid: Pid) -> Unseen {
    let Ok(first) = view.stat(pid) else {
        return Unseen::Raced;
    };
    let Some(started) = start_time::start_ticks(&first) else {
        return Unseen::Raced;
    };
    if !zombie(&first) {
        return Unseen::Candidate(Candidate { pid, started });
    }
    let alone = lone_zombie(&first) && view.tasks(pid).is_ok_and(|tasks| tasks == [pid]);
    let again = view
        .stat(pid)
        .is_ok_and(|again| lone_zombie(&again) && start_time::start_ticks(&again) == Some(started));
    if alone && again {
        Unseen::Exited
    } else {
        Unseen::Raced
    }
}

/// Whether a `/proc/<pid>/stat` line is a zombie's: state, field 3, `Z`.
fn zombie(stat: &[u8]) -> bool {
    start_time::stat_field(stat, 3) == Some(b"Z".as_slice())
}

/// Whether a `/proc/<pid>/stat` line is a zombie's with one thread: `num_threads`, field 20, which
/// `status` shows as `Threads:`.
fn lone_zombie(stat: &[u8]) -> bool {
    zombie(stat) && start_time::stat_field(stat, 20) == Some(b"1".as_slice())
}

/// One pass over `view`'s processes for what `wanted` names, as many requests as arrived together
/// ask: the cost is the pass, not the requests. A process that has gone holds nothing.
///
/// # Errors
///
/// When the processes can't be listed.
pub fn scan(view: &(impl ProcView + ?Sized), wanted: &Wanted) -> io::Result<Scan> {
    let mut found = Scan::default();
    for pid in view.processes()? {
        let ring = match view.descriptors(pid) {
            Ok(descriptors) => {
                let mut ring = false;
                for (fd, open) in descriptors {
                    ring |= open == Open::IoUring;
                    found.record(wanted, Holder { pid, fd }, open);
                }
                ring
            }
            Err(e) if view.gone(&e) => false,
            Err(_) => true,
        };
        if ring {
            match view.unseen(pid) {
                Unseen::Candidate(candidate) => found.candidates.push(candidate),
                Unseen::Exited => {}
                Unseen::Raced => found.raced = true,
            }
        }
    }
    Ok(found)
}

impl Scan {
    /// `holder`'s descriptor `open`, where `wanted` names it: a socket asked for by its inode, the
    /// caller's end of a pair, held by `holder`, or the daemon's end of one.
    fn record(&mut self, wanted: &Wanted, holder: Holder, open: Open) {
        match open {
            Open::Socket(inode) if wanted.inodes.contains(&inode) => {
                self.held.entry(inode).or_default().push(holder);
            }
            Open::Tcp(socket) => {
                let (local, remote) = (unmapped(socket.local), unmapped(socket.remote));
                if wanted.pairs.contains(&(local, remote)) {
                    self.held.entry(socket.id).or_default().push(holder);
                    self.callers
                        .entry((local, remote))
                        .or_default()
                        .insert(socket.id, socket.state);
                } else if wanted.pairs.contains(&(remote, local)) {
                    self.daemons
                        .entry((remote, local))
                        .or_default()
                        .insert(socket.id, socket.state);
                }
            }
            Open::Socket(_) | Open::IoUring | Open::Other => {}
        }
    }
}

/// XNU's `TSI_S_ESTABLISHED` and `TSI_S_CLOSE_WAIT`: a connection the caller hasn't closed, as
/// the daemon's end of it shows.
const MAC_ESTABLISHED: u8 = 4;
const MAC_CLOSE_WAIT: u8 = 5;

/// The id of the caller's end of the connection from `client` to the daemon's `server`, as `scan`
/// found it, where the daemon's end of it is the socket of id `daemon` it accepted. A socket in
/// `TIME_WAIT` is a leftover and doesn't count. The daemon's end must still be live, and the
/// caller's older than it, as a socket connecting is allocated before the one accepting it: a
/// later socket on a tuple reused after a reset is refused.
///
/// # Errors
///
/// `NoEnd`, `Ambiguous`, or `Changed` when the daemon's end isn't the one it accepted, or the
/// caller's end is newer than it.
pub fn end_in(
    scan: &Scan,
    client: SocketAddr,
    server: SocketAddr,
    daemon: u64,
) -> Result<u64, Refused> {
    let pair = (unmapped(client), unmapped(server));
    let mut live = scan
        .callers
        .get(&pair)
        .into_iter()
        .flatten()
        .filter(|&(_, &state)| state != MAC_TIME_WAIT)
        .map(|(&id, _)| id);
    let id = match (live.next(), live.next()) {
        (None, _) => return Err(Refused::NoEnd),
        (Some(id), None) => id,
        (Some(_), Some(_)) => return Err(Refused::Ambiguous),
    };
    let accepted = scan
        .daemons
        .get(&pair)
        .and_then(|ends| ends.get(&daemon))
        .is_some_and(|&state| matches!(state, MAC_ESTABLISHED | MAC_CLOSE_WAIT));
    if !accepted {
        return Err(Refused::Changed(
            "the daemon's end of the caller's connection isn't the one it accepted",
        ));
    }
    if id >= daemon {
        return Err(Refused::Changed(
            "the caller's end is newer than the daemon's end of its connection",
        ));
    }
    Ok(id)
}

/// The processes `scan` found that may hold a socket unseen, as `candidates` gives them, though
/// another changed, or went, while the scan read it: not all there were.
#[must_use]
pub fn candidates_found(scan: &Scan) -> &[Candidate] {
    &scan.candidates
}

/// The processes `scan` found that may hold a socket unseen, in the order it found them, each
/// pinned by its start.
///
/// # Errors
///
/// `Changed` when a process changed, or went, while the scan read it.
pub fn candidates(scan: &Scan) -> Result<&[Candidate], Refused> {
    if scan.raced {
        return Err(Refused::Changed(
            "a process that may hold the caller's socket changed while it was read",
        ));
    }
    Ok(&scan.candidates)
}

/// Whether reading a process through `/proc` failed because it has gone: its directory is no
/// longer there, or `ESRCH`.
pub fn gone_from_proc(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
        || error.raw_os_error() == Some(rustix::io::Errno::SRCH.raw_os_error())
}

/// Whether libproc failed to read a process because it has gone: `ESRCH` alone, as it answers for
/// a zombie too. Anything else, `ENOENT` included, may hide a socket it holds.
pub fn gone_from_libproc(error: &io::Error) -> bool {
    error.raw_os_error() == Some(rustix::io::Errno::SRCH.raw_os_error())
}

/// The processes `scan` found holding `inode`, one descriptor each.
///
/// # Errors
///
/// `NoReadableHolder` when none was found, `TooManyHolders` past `MAX_HOLDERS`.
pub fn holders(scan: &Scan, inode: u64) -> Result<Vec<Holder>, Refused> {
    let mut holders = scan.held.get(&inode).cloned().unwrap_or_default();
    holders.dedup_by_key(|holder| holder.pid);
    match holders.len() {
        0 => Err(Refused::NoReadableHolder {
            unreadable: scan.candidates.len(),
        }),
        n if n > MAX_HOLDERS => Err(Refused::TooManyHolders { holders: n }),
        _ => Ok(holders),
    }
}

/// Each of `holders` as `read` reads it (`of_pid`), each holding `inode` still once read.
///
/// # Errors
///
/// `read`'s refusal, or `HolderChanged` for a holder no longer holding the socket.
pub fn peers(
    view: &(impl ProcView + ?Sized),
    inode: u64,
    holders: &[Holder],
    read: impl Fn(Pid) -> Result<Peer, Refused>,
) -> Result<Vec<Peer>, Refused> {
    holders
        .iter()
        .map(|holder| {
            let peer = read(holder.pid)?;
            match view.descriptor(holder.pid, holder.fd) {
                Ok(open) if open.id() == Some(inode) => Ok(peer),
                _ => Err(Refused::HolderChanged),
            }
        })
        .collect()
}

/// `/proc` itself.
#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy, Default)]
pub struct Proc;

#[cfg(target_os = "linux")]
impl ProcView for Proc {
    fn gone(&self, error: &io::Error) -> bool {
        gone_from_proc(error)
    }

    fn tables(&self) -> io::Result<Option<Vec<String>>> {
        ["/proc/net/tcp", "/proc/net/tcp6"]
            .into_iter()
            .map(|table| match std::fs::read_to_string(table) {
                Err(e) if e.kind() == io::ErrorKind::NotFound && table.ends_with('6') => {
                    Ok(String::new())
                }
                read => read,
            })
            .collect::<io::Result<_>>()
            .map(Some)
    }

    fn processes(&self) -> io::Result<Vec<Pid>> {
        use std::os::unix::fs::MetadataExt as _;
        let uid = rustix::process::geteuid().as_raw();
        let mut pids = Vec::new();
        for entry in std::fs::read_dir("/proc")? {
            let entry = entry?;
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse().ok())
                .and_then(Pid::from_raw)
            else {
                continue;
            };
            match entry.metadata() {
                Ok(meta) if meta.uid() == uid => pids.push(pid),
                Ok(_) => {}
                Err(e) if gone_from_proc(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(pids)
    }

    fn descriptors(&self, pid: Pid) -> io::Result<Vec<(u32, Open)>> {
        use std::os::unix::ffi::OsStrExt as _;
        let dir = format!("/proc/{}/fd", pid.as_raw_pid());
        let mut descriptors = Vec::new();
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let Some(fd) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else {
                continue;
            };
            match std::fs::read_link(entry.path()) {
                Ok(link) => descriptors.push((fd, open_of_link(link.as_os_str().as_bytes()))),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok(descriptors)
    }

    fn descriptor(&self, pid: Pid, fd: u32) -> io::Result<Open> {
        use std::os::unix::ffi::OsStrExt as _;
        let link = std::fs::read_link(format!("/proc/{}/fd/{fd}", pid.as_raw_pid()))?;
        Ok(open_of_link(link.as_os_str().as_bytes()))
    }

    fn unseen(&self, pid: Pid) -> Unseen {
        unseen_in(self, pid)
    }
}

#[cfg(target_os = "linux")]
impl Stats for Proc {
    fn stat(&self, pid: Pid) -> io::Result<Vec<u8>> {
        std::fs::read(format!("/proc/{}/stat", pid.as_raw_pid()))
    }

    fn tasks(&self, pid: Pid) -> io::Result<Vec<Pid>> {
        let mut tasks = Vec::new();
        for entry in std::fs::read_dir(format!("/proc/{}/task", pid.as_raw_pid()))? {
            if let Some(task) = entry?
                .file_name()
                .to_str()
                .and_then(|name| name.parse().ok())
                .and_then(Pid::from_raw)
            {
                tasks.push(task);
            }
        }
        Ok(tasks)
    }
}

/// The most sockets one process may hold for a pass to read it: an order of magnitude past a
/// browser's whole pool (Chromium's is 256 sockets), so only a process holding sockets on purpose
/// passes it. That process is then unreadable, as one whose descriptors can't be read is, so it
/// can't make every pass, the human's own among them, run past its deadline.
pub const MAX_SOCKETS: usize = 4096;

/// libproc's `PROX_FDTYPE_SOCKET`.
const PROX_FDTYPE_SOCKET: u32 = 2;

/// A process's descriptors, `listed` with their libproc types, each socket among them as `info`
/// describes it. A descriptor closed since the list, or closing as it is read, or no longer a
/// socket, holds nothing; `ESRCH`, for a process gone since, is the pass's to read as gone.
///
/// # Errors
///
/// More than `MAX_SOCKETS` sockets, counted before any is read; a description `socket_ends`
/// refuses; or any other error of `info`'s.
pub fn descriptors_by(
    listed: &[(i32, u32)],
    info: impl Fn(i32) -> io::Result<Vec<u8>>,
) -> io::Result<Vec<(u32, Open)>> {
    let sockets: Vec<i32> = listed
        .iter()
        .filter(|&&(_, kind)| kind == PROX_FDTYPE_SOCKET)
        .map(|&(fd, _)| fd)
        .collect();
    if sockets.len() > MAX_SOCKETS {
        return Err(io::Error::other(format!(
            "it holds {} sockets, past the {MAX_SOCKETS} a pass reads",
            sockets.len()
        )));
    }
    let mut descriptors = Vec::with_capacity(sockets.len());
    for fd in sockets {
        let number = u32::try_from(fd)
            .map_err(|_| io::Error::other(format!("a descriptor numbered {fd}")))?;
        let bytes = match info(fd) {
            Ok(bytes) => bytes,
            Err(e)
                if matches!(
                    rustix::io::Errno::from_io_error(&e),
                    Some(rustix::io::Errno::BADF | rustix::io::Errno::NOTSOCK)
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        };
        let open = match socket_ends(&bytes) {
            Ok(Some(socket)) => Open::Tcp(socket),
            Ok(None) => Open::Other,
            Err(Malformed) => {
                return Err(io::Error::other(format!(
                    "descriptor {fd}'s socket_fdinfo of {} bytes can't be read",
                    bytes.len()
                )));
            }
        };
        descriptors.push((number, open));
    }
    Ok(descriptors)
}

/// The id of the daemon's own end of a TCP connection it accepted as `socket`, read as it
/// accepts it, which the pass then finds again (`end_in`); `None` on Linux, where the tables find
/// the caller's end.
///
/// # Errors
///
/// None on Linux.
#[cfg(target_os = "linux")]
pub fn accepted_end(_socket: std::os::fd::BorrowedFd<'_>) -> Result<Option<u64>, Refused> {
    Ok(None)
}

/// The id of the daemon's own end of a TCP connection it accepted as `socket`, read as it
/// accepts it, which the pass then finds again (`end_in`).
///
/// # Errors
///
/// `Unreadable` when libproc can't describe it, or it isn't a TCP socket now.
#[cfg(target_os = "macos")]
pub fn accepted_end(socket: std::os::fd::BorrowedFd<'_>) -> Result<Option<u64>, Refused> {
    use std::os::fd::AsRawFd as _;
    let info = bazhen_holder::process::socket_info(rustix::process::getpid(), socket.as_raw_fd())?;
    match socket_ends(&info) {
        Ok(Some(end)) => Ok(Some(end.id)),
        Ok(None) | Err(Malformed) => Err(Refused::Unreadable(io::Error::other(
            "the daemon's end of the connection isn't a TCP socket libproc can describe",
        ))),
    }
}

/// macOS's libproc.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy, Default)]
pub struct Libproc;

#[cfg(target_os = "macos")]
impl ProcView for Libproc {
    fn tables(&self) -> io::Result<Option<Vec<String>>> {
        Ok(None)
    }

    fn processes(&self) -> io::Result<Vec<Pid>> {
        bazhen_holder::process::uid_pids(rustix::process::geteuid().as_raw())
    }

    fn descriptors(&self, pid: Pid) -> io::Result<Vec<(u32, Open)>> {
        descriptors_by(&bazhen_holder::process::fds(pid)?, |fd| {
            bazhen_holder::process::socket_info(pid, fd)
        })
    }

    fn gone(&self, error: &io::Error) -> bool {
        gone_from_libproc(error)
    }

    fn descriptor(&self, pid: Pid, fd: u32) -> io::Result<Open> {
        let fd = i32::try_from(fd).map_err(io::Error::other)?;
        let bytes = bazhen_holder::process::socket_info(pid, fd)?;
        match socket_ends(&bytes) {
            Ok(Some(socket)) => Ok(Open::Tcp(socket)),
            Ok(None) => Ok(Open::Other),
            Err(Malformed) => Err(io::Error::other("its socket_fdinfo can't be read")),
        }
    }

    /// No candidate is read on macOS, so none is pinned by its start.
    fn unseen(&self, pid: Pid) -> Unseen {
        Unseen::Candidate(Candidate { pid, started: 0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A v4 listener's accepted connection from a v4 client, as `tcp` listed both ends.
    const V4_CLIENT: &str = "  42: 0100007F:CE7A 0100007F:CF77 01 00000000:00000000 00:00000000 \
                             00000000  1000        0 418491568 1 0000000000000000 20 0 0 10 -1";
    const V4_SERVER: &str = "  43: 0100007F:CF77 0100007F:CE7A 01 00000000:00000000 00:00000000 \
                             00000000  1000        0 418491569 1 0000000000000000 20 0 0 10 -1";
    /// A dual-stack client connected to an IPv4 listener, as `tcp6` listed it.
    const MAPPED_CLIENT: &str = "   4: 0000000000000000FFFF00000100007F:CE7A \
                                 0000000000000000FFFF00000100007F:CF77 01 00000000:00000000 \
                                 00:00000000 00000000  1000        0 418491568 2 \
                                 0000000000000000 20 0 0 10 -1";
    /// A client of `::1`, as `tcp6` listed it.
    const V6_CLIENT: &str = "   5: 00000000000000000000000001000000:C75C \
                             00000000000000000000000001000000:BF75 01 00000000:00000000 \
                             00:00000000 00000000  1000        0 418498579 2 0000000000000000 \
                             20 0 0 10 -1";
    const HEADING: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when \
                           retrnsmt   uid  timeout inode";

    fn at(text: &str) -> SocketAddr {
        text.parse().unwrap()
    }

    fn live(local: &str, remote: &str, inode: u64) -> Row {
        Row {
            local: at(local),
            remote: at(remote),
            state: 0x01,
            uid: 1000,
            inode,
        }
    }

    #[test]
    fn reads_a_sockets_ends_owner_and_inode_from_each_table() {
        assert_eq!(
            [row(V4_CLIENT), row(MAPPED_CLIENT), row(V6_CLIENT)],
            [
                Some(live("127.0.0.1:52858", "127.0.0.1:53111", 418_491_568)),
                Some(live(
                    "[::ffff:127.0.0.1]:52858",
                    "[::ffff:127.0.0.1]:53111",
                    418_491_568
                )),
                Some(live("[::1]:51036", "[::1]:49013", 418_498_579)),
            ]
        );
    }

    #[test]
    fn reads_no_socket_from_a_heading_or_a_cut_or_malformed_line() {
        let cut: String = V4_CLIENT.chars().take(60).collect();
        let lines = [
            HEADING.to_owned(),
            String::new(),
            cut,
            V4_CLIENT.replace("0100007F:CE7A", "100007F:CE7A"),
            V4_CLIENT.replace("0100007F:CE7A", "0100007F:CE7A0"),
            V4_CLIENT.replace("0100007F:CE7A", "0100007G:CE7A"),
            V4_CLIENT.replace("0100007F:CE7A", "0100007F0100007F:CE7A"),
            V4_CLIENT.replace("  42:", "  42"),
            V4_CLIENT.replace(" 01 ", " 001 "),
            V4_CLIENT.replace("418491568", "-418491568"),
            V4_CLIENT.replace("418491568", "+418491568"),
            V4_CLIENT.replace("  1000  ", "  -1  "),
        ];
        assert_eq!(lines.map(|line| row(&line)), [None; 12]);
    }

    #[test]
    fn finds_the_callers_end_written_as_ipv4_or_mapped_and_not_the_daemons() {
        let client = at("127.0.0.1:52858");
        let server = at("127.0.0.1:53111");
        let ends = [V4_SERVER, V4_CLIENT, MAPPED_CLIENT].map(|line| row(line).unwrap());
        assert_eq!(
            [
                end_of([ends[0], ends[1]], client, server),
                end_of([ends[0], ends[2]], client, server),
                end_of([ends[0]], client, server),
            ],
            [
                End::Live {
                    uid: 1000,
                    inode: 418_491_568
                },
                End::Live {
                    uid: 1000,
                    inode: 418_491_568
                },
                End::Gone,
            ]
        );
    }

    #[test]
    fn takes_a_leftover_for_no_end_and_two_live_ends_for_no_answer() {
        let client = at("127.0.0.1:52858");
        let server = at("127.0.0.1:53111");
        let end = live("127.0.0.1:52858", "127.0.0.1:53111", 7);
        let waiting = Row {
            state: TIME_WAIT,
            ..end
        };
        let orphan = Row { inode: 0, ..end };
        let mapped = live("[::ffff:127.0.0.1]:52858", "[::ffff:127.0.0.1]:53111", 8);
        assert_eq!(
            [
                end_of([waiting, orphan], client, server),
                end_of([waiting, end, orphan], client, server),
                end_of([end, mapped], client, server),
            ],
            [
                End::Gone,
                End::Live {
                    uid: 1000,
                    inode: 7
                },
                End::Ambiguous
            ]
        );
    }

    /// Linux lists a socket again when sockets come and go between two reads of the table.
    #[test]
    fn reads_the_callers_end_listed_twice_as_one_end() {
        let client = at("127.0.0.1:52858");
        let server = at("127.0.0.1:53111");
        let end = live("127.0.0.1:52858", "127.0.0.1:53111", 7);
        let daemons = live("127.0.0.1:53111", "127.0.0.1:52858", 9);
        assert_eq!(
            end_of([end, daemons, end], client, server),
            End::Live {
                uid: 1000,
                inode: 7
            }
        );
    }

    #[test]
    fn takes_another_socket_or_owner_beside_an_end_listed_twice_for_no_answer() {
        let client = at("127.0.0.1:52858");
        let server = at("127.0.0.1:53111");
        let end = live("127.0.0.1:52858", "127.0.0.1:53111", 7);
        let another = live("127.0.0.1:52858", "127.0.0.1:53111", 8);
        let foreign = Row { uid: 1001, ..end };
        assert_eq!(
            [
                end_of([end, end, another], client, server),
                end_of([end, another, end], client, server),
                end_of([end, end, foreign], client, server),
                end_of([foreign, end], client, server),
            ],
            [End::Ambiguous; 4]
        );
    }

    /// Rows of inode 0 share it with every socket no process holds, so it names none of them.
    #[test]
    fn takes_no_two_rows_of_inode_0_for_one_end() {
        let client = at("127.0.0.1:52858");
        let server = at("127.0.0.1:53111");
        let end = live("127.0.0.1:52858", "127.0.0.1:53111", 7);
        let closing = Row {
            state: 0x04,
            inode: 0,
            ..end
        };
        let closed = Row {
            state: 0x05,
            inode: 0,
            ..end
        };
        assert_eq!(
            [
                end_of([closing, closed], client, server),
                end_of([closing, closing], client, server),
                end_of([closing, end, closed], client, server),
            ],
            [
                End::Gone,
                End::Gone,
                End::Live {
                    uid: 1000,
                    inode: 7
                }
            ]
        );
    }

    mod holders {
        use std::cell::{Cell, RefCell};
        use std::collections::HashMap;

        use super::super::*;
        use super::{V4_CLIENT, V4_SERVER, at};

        /// How a fake process's descriptors read.
        #[derive(Clone)]
        enum Fds {
            Read(Vec<(u32, Vec<u8>)>),
            /// Read as a view with no links describes each descriptor, as macOS's does.
            Opens(Vec<(u32, Open)>),
            Gone,
            /// Gone, as libproc answers it.
            Exited,
            Denied,
        }

        #[derive(Default)]
        struct Fake {
            tables: Vec<String>,
            /// Whether only `ESRCH` says a process has gone, as for libproc.
            libproc: bool,
            processes: Vec<(i32, Fds)>,
            /// What a descriptor reads once its process's line has been read, if not what the
            /// scan saw.
            after: RefCell<HashMap<(i32, u32), Open>>,
            passes: Cell<usize>,
            /// Each process's `stat` lines, one a read and the last again after, `None` for one
            /// gone; a live one started at tick 100 where none are given.
            stats: HashMap<i32, Vec<Option<Vec<u8>>>>,
            stat_reads: RefCell<HashMap<i32, usize>>,
            /// Each process's threads; itself alone where none are given.
            tasks: HashMap<i32, Vec<i32>>,
        }

        /// A `/proc/<pid>/stat` line, in `state` with `threads` threads, started at tick
        /// `started`.
        fn stat_line(raw: i32, state: char, threads: u32, started: u64) -> Vec<u8> {
            format!("{raw} (p) {state} 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 {threads} 0 {started} 0 0")
                .into_bytes()
        }

        impl ProcView for Fake {
            fn tables(&self) -> io::Result<Option<Vec<String>>> {
                Ok((!self.tables.is_empty()).then(|| self.tables.clone()))
            }
            fn processes(&self) -> io::Result<Vec<Pid>> {
                self.passes.set(self.passes.get() + 1);
                Ok(self.processes.iter().map(|(p, _)| pid(*p)).collect())
            }
            fn descriptors(&self, pid: Pid) -> io::Result<Vec<(u32, Open)>> {
                let (_, fds) = self
                    .processes
                    .iter()
                    .find(|(p, _)| *p == pid.as_raw_pid())
                    .unwrap();
                match fds {
                    Fds::Read(fds) => Ok(fds
                        .iter()
                        .map(|(fd, link)| (*fd, open_of_link(link)))
                        .collect()),
                    Fds::Opens(fds) => Ok(fds.clone()),
                    Fds::Gone => Err(io::Error::from(io::ErrorKind::NotFound)),
                    Fds::Exited => Err(rustix::io::Errno::SRCH.into()),
                    Fds::Denied => Err(io::Error::from(io::ErrorKind::PermissionDenied)),
                }
            }
            fn descriptor(&self, pid: Pid, fd: u32) -> io::Result<Open> {
                let raw = pid.as_raw_pid();
                if let Some(open) = self.after.borrow().get(&(raw, fd)) {
                    return Ok(*open);
                }
                match self.descriptors(pid)?.into_iter().find(|(f, _)| *f == fd) {
                    Some((_, open)) => Ok(open),
                    None => Err(io::Error::from(io::ErrorKind::NotFound)),
                }
            }
            fn gone(&self, error: &io::Error) -> bool {
                if self.libproc {
                    gone_from_libproc(error)
                } else {
                    gone_from_proc(error)
                }
            }
            fn unseen(&self, pid: Pid) -> Unseen {
                unseen_in(self, pid)
            }
        }

        impl Stats for Fake {
            fn stat(&self, pid: Pid) -> io::Result<Vec<u8>> {
                let raw = pid.as_raw_pid();
                let Some(lines) = self.stats.get(&raw) else {
                    return Ok(stat_line(raw, 'S', 1, 100));
                };
                let mut reads = self.stat_reads.borrow_mut();
                let read = reads.entry(raw).or_default();
                let line = lines.get(*read).or(lines.last()).cloned().flatten();
                *read += 1;
                line.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
            }
            fn tasks(&self, of: Pid) -> io::Result<Vec<Pid>> {
                let raw = of.as_raw_pid();
                Ok(self
                    .tasks
                    .get(&raw)
                    .map_or_else(|| vec![of], |tasks| tasks.iter().map(|t| pid(*t)).collect()))
            }
        }

        fn pid(raw: i32) -> Pid {
            Pid::from_raw(raw).unwrap()
        }

        fn socket(inode: u64) -> Vec<u8> {
            format!("socket:[{inode}]").into_bytes()
        }

        fn read(fds: &[(u32, Vec<u8>)]) -> Fds {
            Fds::Read(fds.to_vec())
        }

        fn inodes(of: &[u64]) -> Wanted {
            let mut wanted = Wanted::default();
            for &inode in of {
                wanted.inode(inode);
            }
            wanted
        }

        fn peer(raw: i32) -> Peer {
            Peer {
                pid: pid(raw),
                name: String::new(),
                session: None,
                codex_server: None,
                codex_server_session: None,
                environment_withheld: false,
                ancestors: vec![],
                names: vec![],
            }
        }

        fn table(lines: &[&str]) -> Vec<String> {
            vec![lines.join("\n"), String::new()]
        }

        const CLIENT: &str = "127.0.0.1:52858";
        const SERVER: &str = "127.0.0.1:53111";

        #[test]
        fn finds_the_inode_of_the_callers_end_and_refuses_one_it_cant_name() {
            let view = |lines: &[&str]| Fake {
                tables: table(lines),
                ..Fake::default()
            };
            let other = V4_CLIENT.replace("  1000  ", "  1001  ");
            let twice = V4_CLIENT.replace("418491568", "7");
            let ends = [
                end(&view(&[V4_SERVER, V4_CLIENT]), at(CLIENT), at(SERVER), 1000),
                end(&view(&[V4_SERVER]), at(CLIENT), at(SERVER), 1000),
                end(&view(&[V4_CLIENT, &twice]), at(CLIENT), at(SERVER), 1000),
                end(&view(&[&other]), at(CLIENT), at(SERVER), 1000),
            ];
            assert_eq!(
                ends.map(|e| e.map_err(|r| r.to_string())),
                [
                    Ok(Some(418_491_568)),
                    Err(Refused::NoEnd.to_string()),
                    Err(Refused::Ambiguous.to_string()),
                    Err(Refused::Foreign { uid: 1001 }.to_string()),
                ]
            );
        }

        /// Every process that could hold a socket no link shows is kept, pinned by the start its
        /// `stat` gave the scan: one whose descriptors can't be read, and one holding an `io_uring`.
        #[test]
        fn keeps_each_unreadable_process_and_each_io_uring_holder_as_a_candidate() {
            let view = Fake {
                processes: vec![
                    (10, Fds::Denied),
                    (11, read(&[(3, IO_URING.to_vec()), (4, socket(9))])),
                    (12, read(&[(3, b"anon_inode:[eventfd]".to_vec())])),
                    (13, Fds::Gone),
                ],
                stats: HashMap::from([(10, vec![Some(stat_line(10, 'S', 4, 500))])]),
                ..Fake::default()
            };
            let found = scan(&view, &inodes(&[7])).unwrap();
            assert_eq!(
                (
                    candidates(&found)
                        .map(<[_]>::to_vec)
                        .map_err(|r| r.to_string()),
                    holders(&found, 7).map_err(|r| r.to_string()),
                ),
                (
                    Ok(vec![
                        Candidate {
                            pid: pid(10),
                            started: 500
                        },
                        Candidate {
                            pid: pid(11),
                            started: 100
                        },
                    ]),
                    Err(Refused::NoReadableHolder { unreadable: 2 }.to_string()),
                )
            );
        }

        /// A zombie holds nothing once every thread of it has exited, which its `stat`, its
        /// `task` and its `stat` again must each say, the same start both times. A zombie read any
        /// other way, or an unreadable process that goes before its `stat` is read, is a race.
        #[test]
        fn leaves_out_a_zombie_only_once_its_every_thread_has_exited_and_else_calls_it_a_race() {
            let zombie = |threads| Some(stat_line(10, 'Z', threads, 500));
            let scanned = |stats: Vec<Option<Vec<u8>>>, tasks: Vec<i32>| {
                let view = Fake {
                    processes: vec![(10, Fds::Denied)],
                    stats: HashMap::from([(10, stats)]),
                    tasks: HashMap::from([(10, tasks)]),
                    ..Fake::default()
                };
                let found = scan(&view, &inodes(&[7])).unwrap();
                candidates(&found)
                    .map(<[_]>::to_vec)
                    .map_err(|r| r.to_string())
            };
            let raced = Err(Refused::Changed(
                "a process that may hold the caller's socket changed while it was read",
            )
            .to_string());
            assert_eq!(
                [
                    scanned(vec![zombie(1), zombie(1)], vec![10]),
                    scanned(vec![zombie(2), zombie(2)], vec![10]),
                    scanned(vec![zombie(1), zombie(1)], vec![10, 11]),
                    scanned(vec![zombie(1), Some(stat_line(10, 'Z', 1, 501))], vec![10]),
                    scanned(vec![zombie(1), None], vec![10]),
                    scanned(vec![None], vec![10]),
                ],
                [
                    Ok(vec![]),
                    raced.clone(),
                    raced.clone(),
                    raced.clone(),
                    raced.clone(),
                    raced,
                ]
            );
        }

        /// A candidate is read on this host's `/proc` pinned to its start: this test's own
        /// process, made non-dumpable as `sshd` is so that the kernel hides its environment, is
        /// read with that environment taken as withheld; and pinned to another start, as a
        /// process that took its pid would show, it is a race.
        #[cfg(target_os = "linux")]
        #[test]
        fn reads_a_candidate_pinned_to_its_start_and_calls_another_start_a_race() {
            use rustix::process::{DumpableBehavior, getpid, set_dumpable_behavior};
            /// This process non-dumpable while it lives, and dumpable again after, a panic
            /// included.
            struct NotDumpable;
            impl Drop for NotDumpable {
                fn drop(&mut self) {
                    set_dumpable_behavior(DumpableBehavior::Dumpable).unwrap();
                }
            }
            let me = getpid();
            let started = start_time::start_ticks(&Proc.stat(me).unwrap()).unwrap();
            set_dumpable_behavior(DumpableBehavior::NotDumpable).unwrap();
            let dumpable_again = NotDumpable;
            let hidden =
                std::fs::read(format!("/proc/{}/environ", me.as_raw_pid())).map_err(|e| e.kind());
            let read = crate::candidate_of(Candidate { pid: me, started });
            let moved = crate::candidate_of(Candidate {
                pid: me,
                started: started + 1,
            });
            drop(dumpable_again);
            assert_eq!(
                (
                    hidden,
                    read.map(|peer| (peer.pid, peer.environment_withheld))
                        .map_err(|r| r.to_string()),
                    moved.map(|peer| peer.pid).map_err(|r| r.to_string()),
                ),
                (
                    Err(io::ErrorKind::PermissionDenied),
                    Ok((me, true)),
                    Err(Refused::Changed(
                        "a process that may hold the caller's socket went while it was read"
                    )
                    .to_string()),
                )
            );
        }

        /// A candidate that is exiting, from the first read of it or from one after, is a race: it
        /// is on its way out, whoever's it is, and never one that can't be read for sure.
        #[cfg(target_os = "linux")]
        #[test]
        fn calls_a_candidate_that_is_exiting_a_race() {
            let me = rustix::process::getpid();
            let started = start_time::start_ticks(&Proc.stat(me).unwrap()).unwrap();
            let exiting_from = |read: usize| {
                let reads = std::cell::Cell::new(0);
                crate::candidate_by(Candidate { pid: me, started }, |at| {
                    reads.set(reads.get() + 1);
                    if at == me && reads.get() >= read {
                        Ok(format!(
                            "{} (p) R 1 1 1 0 -1 4 0 0 0 0 0 0 0 0 20 0 1 0 {started}",
                            me.as_raw_pid()
                        )
                        .into_bytes())
                    } else {
                        crate::stat_of(at)
                    }
                })
                .map(|peer| peer.pid)
                .map_err(|refused| refused.to_string())
            };
            let went = Err(Refused::Changed(
                "a process that may hold the caller's socket went while it was read",
            )
            .to_string());
            assert_eq!(
                [exiting_from(1), exiting_from(2), exiting_from(usize::MAX)],
                [went.clone(), went, Ok(me)]
            );
        }

        #[test]
        fn finds_each_holder_of_each_socket_asked_in_one_pass() {
            let view = Fake {
                processes: vec![
                    (10, read(&[(0, b"/dev/null".to_vec()), (3, socket(7))])),
                    (11, read(&[(4, socket(8)), (5, socket(9))])),
                    (12, read(&[(6, b"pipe:[7]".to_vec()), (7, socket(7))])),
                ],
                ..Fake::default()
            };
            let found = scan(&view, &inodes(&[7, 8])).unwrap();
            let seven = holders(&found, 7).map_err(|r| r.to_string());
            let eight = holders(&found, 8).map_err(|r| r.to_string());
            assert_eq!(
                (seven, eight, view.passes.get()),
                (
                    Ok(vec![
                        Holder {
                            pid: pid(10),
                            fd: 3
                        },
                        Holder {
                            pid: pid(12),
                            fd: 7
                        }
                    ]),
                    Ok(vec![Holder {
                        pid: pid(11),
                        fd: 4
                    }]),
                    1
                )
            );
        }

        #[test]
        fn counts_a_gone_process_as_holding_nothing_and_an_unreadable_one_as_unknown() {
            let view = |holder: Fds| Fake {
                processes: vec![(10, Fds::Gone), (11, Fds::Denied), (12, holder)],
                ..Fake::default()
            };
            let alone = scan(&view(Fds::Gone), &inodes(&[7])).unwrap();
            let beside = scan(&view(read(&[(3, socket(7))])), &inodes(&[7])).unwrap();
            assert_eq!(
                (
                    holders(&alone, 7).map_err(|r| r.to_string()),
                    holders(&beside, 7).map_err(|r| r.to_string()),
                ),
                (
                    Err(Refused::NoReadableHolder { unreadable: 1 }.to_string()),
                    Ok(vec![Holder {
                        pid: pid(12),
                        fd: 3
                    }]),
                )
            );
        }

        #[test]
        fn reads_a_process_holding_the_socket_twice_once_and_refuses_too_many_holders() {
            let many = |n: i32| Fake {
                processes: (1..=n)
                    .map(|p| (p, read(&[(3, socket(7)), (4, socket(7))])))
                    .collect(),
                ..Fake::default()
            };
            let most = scan(&many(16), &inodes(&[7])).unwrap();
            let past = scan(&many(17), &inodes(&[7])).unwrap();
            assert_eq!(
                (
                    holders(&most, 7)
                        .map(|h| h.len())
                        .map_err(|r| r.to_string()),
                    holders(&past, 7)
                        .map(|h| h.len())
                        .map_err(|r| r.to_string()),
                ),
                (
                    Ok(16),
                    Err(Refused::TooManyHolders { holders: 17 }.to_string())
                )
            );
        }

        #[test]
        fn refuses_a_holder_whose_socket_changed_hands_while_its_line_was_read() {
            let view = Fake {
                processes: vec![(10, read(&[(3, socket(7))])), (11, read(&[(4, socket(7))]))],
                ..Fake::default()
            };
            let found = holders(&scan(&view, &inodes(&[7])).unwrap(), 7).unwrap();
            let held = peers(&view, 7, &found, |p| Ok(peer(p.as_raw_pid())));
            view.after.borrow_mut().insert((11, 4), Open::Socket(8));
            let changed = peers(&view, 7, &found, |p| Ok(peer(p.as_raw_pid())));
            let refused = peers(&view, 7, &found, |_| Err(Refused::Endless));
            assert_eq!(
                [held, changed, refused].map(|p| p.map_err(|r| r.to_string())),
                [
                    Ok(vec![peer(10), peer(11)]),
                    Err(Refused::HolderChanged.to_string()),
                    Err(Refused::Endless.to_string()),
                ]
            );
        }

        const MAC_CLIENT: &str = "127.0.0.1:52858";
        const MAC_SERVER: &str = "127.0.0.1:7900";
        /// The daemon's own end of the caller's connection, as it pinned it when it accepted it.
        const DAEMON_END: u64 = 60;

        fn tcp(id: u64, local: &str, remote: &str, state: u8) -> Open {
            Open::Tcp(TcpSocket {
                id,
                local: at(local),
                remote: at(remote),
                state,
            })
        }

        /// A caller's end, connected from `MAC_CLIENT` to `MAC_SERVER`.
        fn caller(id: u64, state: u8) -> Open {
            tcp(id, MAC_CLIENT, MAC_SERVER, state)
        }

        /// The daemon, pid 1, holding its end of the connection as `end`, beside its listener.
        fn daemon(end: Open) -> (i32, Fds) {
            let listener = tcp(2, "127.0.0.1:7900", "0.0.0.0:0", 1);
            (1, Fds::Opens(vec![(5, listener), (6, end)]))
        }

        fn accepted(state: u8) -> (i32, Fds) {
            daemon(tcp(DAEMON_END, MAC_SERVER, MAC_CLIENT, state))
        }

        fn opens(fds: &[(u32, Open)]) -> Fds {
            Fds::Opens(fds.to_vec())
        }

        /// One pass over `processes` for the connection from `MAC_CLIENT` to `MAC_SERVER`, and
        /// the pids `end_in` and `holders` find holding the caller's end.
        fn by_pair(processes: Vec<(i32, Fds)>) -> Result<Vec<i32>, String> {
            let view = Fake {
                processes,
                ..Fake::default()
            };
            let mut wanted = Wanted::default();
            wanted.pair(at(MAC_CLIENT), at(MAC_SERVER));
            let scan = scan(&view, &wanted).unwrap();
            end_in(&scan, at(MAC_CLIENT), at(MAC_SERVER), DAEMON_END)
                .and_then(|id| holders(&scan, id))
                .map(|found| found.iter().map(|h| h.pid.as_raw_pid()).collect())
                .map_err(|r| r.to_string())
        }

        #[test]
        fn finds_the_callers_end_by_its_pair_and_never_the_daemons_own() {
            let mapped = tcp(40, "[::ffff:127.0.0.1]:52858", "[::ffff:127.0.0.1]:7900", 4);
            let other = tcp(41, "127.0.0.1:52859", MAC_SERVER, 4);
            assert_eq!(
                [
                    by_pair(vec![accepted(4), (10, opens(&[(3, caller(40, 4))]))]),
                    by_pair(vec![
                        accepted(5),
                        (10, opens(&[(3, caller(40, 9)), (4, other)])),
                        (11, opens(&[(7, mapped)])),
                        (12, opens(&[(3, other)])),
                    ]),
                    by_pair(vec![accepted(4), (10, Fds::Denied), (11, Fds::Gone)]),
                ],
                [
                    Ok(vec![10]),
                    Ok(vec![10, 11]),
                    Err(Refused::NoEnd.to_string()),
                ]
            );
        }

        #[test]
        fn refuses_two_live_ends_on_the_pair_and_passes_over_one_in_time_wait() {
            assert_eq!(
                [
                    by_pair(vec![
                        accepted(4),
                        (10, opens(&[(3, caller(40, 4))])),
                        (11, opens(&[(3, caller(41, 4))])),
                    ]),
                    by_pair(vec![
                        accepted(4),
                        (
                            10,
                            opens(&[(3, caller(39, MAC_TIME_WAIT)), (4, caller(40, 4))])
                        ),
                    ]),
                    by_pair(vec![
                        accepted(4),
                        (10, opens(&[(3, caller(40, MAC_TIME_WAIT))]))
                    ]),
                ],
                [
                    Err(Refused::Ambiguous.to_string()),
                    Ok(vec![10]),
                    Err(Refused::NoEnd.to_string()),
                ]
            );
        }

        #[test]
        fn refuses_a_caller_once_the_daemons_end_isnt_the_one_it_accepted_or_is_older() {
            let held = |id| (10, opens(&[(3, caller(id, 4))]));
            let not_accepted = Refused::Changed(
                "the daemon's end of the caller's connection isn't the one it accepted",
            );
            let newer = Refused::Changed(
                "the caller's end is newer than the daemon's end of its connection",
            );
            assert_eq!(
                [
                    by_pair(vec![(1, opens(&[])), held(40)]),
                    by_pair(vec![accepted(8), held(40)]),
                    by_pair(vec![accepted(0), held(40)]),
                    by_pair(vec![daemon(tcp(61, MAC_SERVER, MAC_CLIENT, 4)), held(40)]),
                    by_pair(vec![accepted(4), held(DAEMON_END + 1)]),
                    by_pair(vec![accepted(4), held(DAEMON_END)]),
                    by_pair(vec![accepted(5), held(40)]),
                ],
                [
                    Err(not_accepted.to_string()),
                    Err(not_accepted.to_string()),
                    Err(not_accepted.to_string()),
                    Err(not_accepted.to_string()),
                    Err(newer.to_string()),
                    Err(newer.to_string()),
                    Ok(vec![10]),
                ]
            );
        }

        #[test]
        fn takes_only_esrch_as_gone_where_libproc_reads_a_process_and_keeps_proc_as_it_was() {
            let unreadable = |libproc, fds| {
                let view = Fake {
                    processes: vec![accepted(4), (11, fds)],
                    libproc,
                    ..Fake::default()
                };
                let mut wanted = Wanted::default();
                wanted.pair(at(MAC_CLIENT), at(MAC_SERVER));
                let found = scan(&view, &wanted).unwrap();
                candidates(&found)
                    .unwrap()
                    .iter()
                    .map(|c| c.pid.as_raw_pid())
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                [
                    unreadable(true, Fds::Exited),
                    unreadable(true, Fds::Gone),
                    unreadable(true, Fds::Denied),
                    unreadable(false, Fds::Exited),
                    unreadable(false, Fds::Gone),
                    unreadable(false, Fds::Denied),
                ],
                [vec![], vec![11], vec![11], vec![], vec![], vec![11]]
            );
        }

        #[test]
        fn refuses_a_holder_whose_tcp_socket_changed_after_its_walk() {
            let view = Fake {
                processes: vec![accepted(4), (10, opens(&[(3, caller(40, 4))]))],
                ..Fake::default()
            };
            let mut wanted = Wanted::default();
            wanted.pair(at(MAC_CLIENT), at(MAC_SERVER));
            let scan = scan(&view, &wanted).unwrap();
            let id = end_in(&scan, at(MAC_CLIENT), at(MAC_SERVER), DAEMON_END).unwrap();
            let found = holders(&scan, id).unwrap();
            let held = peers(&view, id, &found, |p| Ok(peer(p.as_raw_pid())));
            view.after.borrow_mut().insert((10, 3), caller(42, 4));
            let changed = peers(&view, id, &found, |p| Ok(peer(p.as_raw_pid())));
            view.after.borrow_mut().insert((10, 3), Open::Other);
            let closed = peers(&view, id, &found, |p| Ok(peer(p.as_raw_pid())));
            assert_eq!(
                [held, changed, closed].map(|p| p.map_err(|r| r.to_string())),
                [
                    Ok(vec![peer(10)]),
                    Err(Refused::HolderChanged.to_string()),
                    Err(Refused::HolderChanged.to_string()),
                ]
            );
        }

        #[cfg(target_os = "linux")]
        #[test]
        fn finds_this_process_as_the_holder_of_its_own_loopback_connection() {
            use std::net::{TcpListener, TcpStream};
            use std::time::{SystemTime, UNIX_EPOCH};

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let server = listener.local_addr().unwrap();
            let caller = TcpStream::connect(server).unwrap();
            let (_accepted, client) = listener.accept().unwrap();
            let uid = rustix::process::geteuid().as_raw();
            let now = u64::try_from(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
                    .div_ceil(1000),
            )
            .unwrap();
            let read = end(&Proc, client, server, uid).and_then(|inode| {
                let inode = inode.ok_or(Refused::NoEnd)?;
                let scanned = scan(&Proc, &inodes(&[inode]))?;
                let found = holders(&scanned, inode)?;
                peers(&Proc, inode, &found, |p| crate::of_pid(p, now))
            });
            assert_eq!(
                (
                    read.map(|peers| peers.iter().map(|p| p.pid).collect::<Vec<_>>())
                        .map_err(|r| r.to_string()),
                    caller.local_addr().unwrap()
                ),
                (Ok(vec![rustix::process::getpid()]), client)
            );
        }
    }

    mod mac_socket {
        use super::super::*;
        use super::at;

        /// `socket` as `proc_pidfdinfo` writes it over `background`, with `vflag` saying its
        /// family as `insi_vflag` does, and `soi_family` the one its local address is of: an IPv4
        /// address after 12 bytes of whatever `background` has there.
        pub(super) fn image(
            socket: TcpSocket,
            vflag: u8,
            background: &[u8; SOCKET_FDINFO_SIZE],
        ) -> [u8; SOCKET_FDINFO_SIZE] {
            let mut info = *background;
            let mut put = |at: usize, bytes: &[u8]| {
                info[at..at + bytes.len()].copy_from_slice(bytes);
            };
            let family = if socket.local.is_ipv4() {
                AF_INET
            } else {
                AF_INET6
            };
            put(KIND_AT, &SOCKINFO_TCP.to_ne_bytes());
            put(FAMILY_AT, &family.to_ne_bytes());
            put(PROTOCOL_AT, &IPPROTO_TCP.to_ne_bytes());
            put(VFLAG_AT, &[vflag]);
            put(STATE_AT, &i32::from(socket.state).to_ne_bytes());
            put(GENERATION_AT, &socket.id.to_ne_bytes());
            for (end, address_at, port_at) in [
                (socket.local, LOCAL_ADDRESS_AT, LOCAL_PORT_AT),
                (socket.remote, FOREIGN_ADDRESS_AT, FOREIGN_PORT_AT),
            ] {
                let port = i32::from(end.port().to_be());
                put(port_at, &port.to_ne_bytes());
                match end.ip() {
                    IpAddr::V4(v4) => put(address_at + V4_IN_ADDRESS, &v4.octets()),
                    IpAddr::V6(v6) => put(address_at, &v6.octets()),
                }
            }
            info
        }

        fn socket(local: &str, remote: &str) -> TcpSocket {
            TcpSocket {
                id: 0x1_0000_0042,
                local: at(local),
                remote: at(remote),
                state: 4,
            }
        }

        const NOTHING: [u8; SOCKET_FDINFO_SIZE] = [0; SOCKET_FDINFO_SIZE];
        const NOISE: [u8; SOCKET_FDINFO_SIZE] = [0xA5; SOCKET_FDINFO_SIZE];

        pub(super) fn with(
            info: &[u8; SOCKET_FDINFO_SIZE],
            at: usize,
            bytes: &[u8],
        ) -> [u8; SOCKET_FDINFO_SIZE] {
            let mut info = *info;
            info[at..at + bytes.len()].copy_from_slice(bytes);
            info
        }

        #[test]
        fn reads_a_tcp_sockets_generation_ends_and_state_whatever_the_bytes_around_them() {
            let v4 = socket("127.0.0.1:52000", "127.0.0.1:7900");
            let v6 = socket("[::1]:52000", "[::1]:7900");
            for background in [NOTHING, NOISE] {
                assert_eq!(socket_ends(&image(v4, INI_IPV4, &background)), Ok(Some(v4)));
                assert_eq!(socket_ends(&image(v6, INI_IPV6, &background)), Ok(Some(v6)));
            }
        }

        /// A dual-stack socket's addresses are read as IPv4 where its flag says IPv4, as XNU flags
        /// one connected to an IPv4 address, whatever else it says, and as the IPv4-mapped IPv6
        /// address otherwise, which `end_of` reads as the IPv4 address it maps.
        #[test]
        fn reads_a_dual_stack_socket_as_its_flag_says() {
            let mapped = socket("[::ffff:127.0.0.1]:52000", "[::ffff:127.0.0.1]:7900");
            let image = image(mapped, INI_IPV6, &NOISE);
            assert_eq!(socket_ends(&image), Ok(Some(mapped)));
            let v4 = socket("127.0.0.1:52000", "127.0.0.1:7900");
            for vflag in [INI_IPV4, INI_IPV4 | INI_IPV6] {
                assert_eq!(socket_ends(&with(&image, VFLAG_AT, &[vflag])), Ok(Some(v4)));
            }
        }

        #[test]
        fn reads_a_port_in_network_order() {
            let info = image(socket("127.0.0.1:1", "127.0.0.1:7900"), INI_IPV4, &NOTHING);
            assert_eq!(
                info[LOCAL_PORT_AT..LOCAL_PORT_AT + 4],
                i32::from(u16::from_ne_bytes([0, 1])).to_ne_bytes()
            );
            assert_eq!(
                socket_ends(&info).map(|s| s.map(|s| s.local.port())),
                Ok(Some(1))
            );
        }

        /// A socket of another kind holds no TCP connection, as a TCP socket whose control block
        /// has gone no longer does, and is read as no TCP socket at all, whatever its other
        /// fields say.
        #[test]
        fn reads_a_socket_of_another_kind_as_none() {
            let good = image(
                socket("127.0.0.1:52000", "127.0.0.1:7900"),
                INI_IPV4,
                &NOISE,
            );
            for kind in [0i32, 1, 3] {
                assert_eq!(
                    socket_ends(&with(&good, KIND_AT, &kind.to_ne_bytes())),
                    Ok(None)
                );
            }
            assert_eq!(
                socket_ends(&with(&NOISE, KIND_AT, &1i32.to_ne_bytes())),
                Ok(None)
            );
        }

        #[test]
        fn refuses_what_isnt_one_tcp_socket_of_this_layout() {
            let good = image(
                socket("127.0.0.1:52000", "127.0.0.1:7900"),
                INI_IPV4,
                &NOISE,
            );
            let v6 = image(socket("[::1]:52000", "[::1]:7900"), INI_IPV6, &NOISE);
            let int = i32::to_ne_bytes;
            assert!(matches!(socket_ends(&good), Ok(Some(_))));
            for malformed in [
                &good[..SOCKET_FDINFO_SIZE - 1],
                &[good.as_slice(), &[0]].concat(),
                &with(&good, FAMILY_AT, &int(1)),
                &with(&good, FAMILY_AT, &int(10)),
                &with(&good, PROTOCOL_AT, &int(0)),
                &with(&good, PROTOCOL_AT, &int(17)),
                &with(&good, VFLAG_AT, &[0]),
                &with(&good, VFLAG_AT, &[INI_IPV6]),
                &with(&v6, VFLAG_AT, &[0]),
                &with(&good, STATE_AT, &int(11)),
                &with(&good, STATE_AT, &int(-1)),
                &with(&good, LOCAL_PORT_AT, &int(0x1_0000)),
                &with(&good, FOREIGN_PORT_AT, &int(-1)),
                &with(&good, GENERATION_AT, &0u64.to_ne_bytes()),
            ] {
                assert_eq!(socket_ends(malformed), Err(Malformed));
            }
            assert_eq!(
                socket_ends(&with(&good, STATE_AT, &int(MAC_TIME_WAIT.into())))
                    .map(|s| s.map(|s| s.state)),
                Ok(Some(MAC_TIME_WAIT))
            );
        }

        /// What libproc answers for a TCP socket whose control block is torn down as it closes,
        /// while a descriptor still names it: TCP kind, protocol and family, no family flag and
        /// state 0, whatever its other fields hold. It holds no connection, as a socket whose kind
        /// has gone no longer does. With a family flag it is the closed socket it says; with any
        /// other state, flag bits, family or protocol it stays unreadable.
        #[test]
        fn reads_a_tcp_socket_torn_down_as_it_closes_as_none() {
            let int = i32::to_ne_bytes;
            let v4 = socket("127.0.0.1:52000", "127.0.0.1:7900");
            let v6 = socket("[::1]:52000", "[::1]:7900");
            for background in [NOTHING, NOISE] {
                for (socket, vflag) in [(v4, INI_IPV4), (v6, INI_IPV6)] {
                    let live = image(socket, vflag, &background);
                    let closed = with(&with(&live, VFLAG_AT, &[0]), STATE_AT, &int(0));
                    assert_eq!(socket_ends(&closed), Ok(None));
                    assert_eq!(
                        socket_ends(&with(&live, STATE_AT, &int(0))).map(|s| s.map(|s| s.state)),
                        Ok(Some(0))
                    );
                    let unlike = (1..=MAC_TIME_WAIT)
                        .map(|state| with(&closed, STATE_AT, &int(state.into())))
                        .chain([
                            with(&closed, VFLAG_AT, &[0x4]),
                            with(&closed, VFLAG_AT, &[0x80]),
                            with(&closed, FAMILY_AT, &int(1)),
                            with(&closed, PROTOCOL_AT, &int(17)),
                        ]);
                    for malformed in unlike {
                        assert_eq!(socket_ends(&malformed), Err(Malformed));
                    }
                    assert_eq!(
                        socket_ends(&closed[..SOCKET_FDINFO_SIZE - 1]),
                        Err(Malformed)
                    );
                }
            }
        }
    }

    mod libproc_descriptors {
        use std::cell::Cell;

        use super::super::*;
        use super::{at, mac_socket};

        const SOCKET: u32 = 2;
        const VNODE: u32 = 1;

        fn described(id: u64) -> TcpSocket {
            TcpSocket {
                id,
                local: at("127.0.0.1:52858"),
                remote: at("127.0.0.1:7900"),
                state: 4,
            }
        }

        fn errno(errno: rustix::io::Errno) -> io::Error {
            io::Error::from_raw_os_error(errno.raw_os_error())
        }

        fn raw(error: &io::Error) -> Option<i32> {
            error.raw_os_error()
        }

        #[test]
        fn reads_each_socket_and_passes_over_one_closed_or_no_longer_a_socket() {
            let asked = Cell::new(Vec::new());
            let listed = [
                (0, VNODE),
                (3, SOCKET),
                (4, SOCKET),
                (5, SOCKET),
                (6, SOCKET),
            ];
            let found = descriptors_by(&listed, |fd| {
                asked.set([asked.take(), vec![fd]].concat());
                match fd {
                    3 => Ok(mac_socket::image(described(40), 1, &[0; 792]).to_vec()),
                    4 => Err(errno(rustix::io::Errno::BADF)),
                    5 => Err(errno(rustix::io::Errno::NOTSOCK)),
                    _ => Ok(vec![0; SOCKET_FDINFO_SIZE]),
                }
            });
            assert_eq!(
                (found.map_err(|e| raw(&e)), asked.take()),
                (
                    Ok(vec![(3, Open::Tcp(described(40))), (6, Open::Other)]),
                    vec![3, 4, 5, 6]
                )
            );
        }

        #[test]
        fn refuses_a_process_that_cant_be_read_for_sure() {
            let one = [(3, SOCKET)];
            let failing = |errno_of: rustix::io::Errno| {
                descriptors_by(&one, |_| Err(errno(errno_of))).map_err(|e| raw(&e))
            };
            let grown = descriptors_by(&one, |_| Ok(vec![0; SOCKET_FDINFO_SIZE + 8]));
            assert_eq!(
                [
                    failing(rustix::io::Errno::PERM),
                    failing(rustix::io::Errno::NOMEM),
                    failing(rustix::io::Errno::SRCH),
                ],
                [
                    Err(Some(rustix::io::Errno::PERM.raw_os_error())),
                    Err(Some(rustix::io::Errno::NOMEM.raw_os_error())),
                    Err(Some(rustix::io::Errno::SRCH.raw_os_error())),
                ]
            );
            assert_eq!(
                grown.map_err(|e| e.to_string()),
                Err("descriptor 3's socket_fdinfo of 800 bytes can't be read".to_owned())
            );
        }

        /// A socket closing while the pass reads it, its control block torn down, holds nothing,
        /// as one closed since the list does: the process's other sockets are read. One with a
        /// live state and no family flag still can't be read for sure.
        #[test]
        fn reads_a_process_past_a_socket_torn_down_as_it_closes() {
            let live = mac_socket::image(described(40), INI_IPV4, &[0; SOCKET_FDINFO_SIZE]);
            let read = |state: i32| {
                let sibling = mac_socket::with(
                    &mac_socket::with(&live, VFLAG_AT, &[0]),
                    STATE_AT,
                    &state.to_ne_bytes(),
                );
                descriptors_by(&[(3, SOCKET), (4, SOCKET)], |fd| {
                    Ok(if fd == 3 { live } else { sibling }.to_vec())
                })
                .map_err(|e| e.to_string())
            };
            assert_eq!(
                [read(0), read(4)],
                [
                    Ok(vec![(3, Open::Tcp(described(40))), (4, Open::Other)]),
                    Err("descriptor 4's socket_fdinfo of 792 bytes can't be read".to_owned()),
                ]
            );
        }

        #[test]
        fn refuses_a_process_holding_more_sockets_than_a_pass_reads_before_reading_one() {
            let read = Cell::new(0);
            let holding = |sockets: i32| {
                let listed: Vec<_> = (0..sockets)
                    .map(|fd| (fd, SOCKET))
                    .chain([(9999, VNODE)])
                    .collect();
                descriptors_by(&listed, |_| {
                    read.set(read.get() + 1);
                    Ok(vec![0; SOCKET_FDINFO_SIZE])
                })
                .map(|found| found.len())
                .map_err(|e| e.to_string())
            };
            let most = i32::try_from(MAX_SOCKETS).unwrap();
            assert_eq!(
                [
                    (holding(most), read.replace(0)),
                    (holding(most + 1), read.replace(0))
                ],
                [
                    (Ok(MAX_SOCKETS), MAX_SOCKETS),
                    (
                        Err("it holds 4097 sockets, past the 4096 a pass reads".to_owned()),
                        0
                    ),
                ]
            );
        }
    }

    #[cfg(target_os = "macos")]
    mod libproc {
        use std::net::{TcpListener, TcpStream};
        use std::os::fd::AsRawFd;
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};

        use super::super::*;

        /// The TCP socket this process's descriptor `fd` is, as libproc describes it.
        fn own(fd: &impl AsRawFd) -> TcpSocket {
            let info =
                bazhen_holder::process::socket_info(rustix::process::getpid(), fd.as_raw_fd())
                    .unwrap();
            socket_ends(&info).unwrap().unwrap()
        }

        /// A loopback connection, its listener, the caller's end and the end it accepted.
        fn connection() -> (TcpListener, TcpStream, TcpStream) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let caller = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (accepted, _) = listener.accept().unwrap();
            (listener, caller, accepted)
        }

        /// What one pass over this user's processes finds of `caller`'s end, with the daemon's
        /// pinned as `accepted`: its id and its holders, and how long the pass took.
        fn pass(
            caller: &TcpStream,
            accepted: &TcpStream,
        ) -> (Result<(u64, Vec<Pid>), String>, Duration) {
            let (client, server) = (caller.local_addr().unwrap(), caller.peer_addr().unwrap());
            let mut wanted = Wanted::default();
            wanted.pair(client, server);
            let started = Instant::now();
            let scan = scan(&Libproc, &wanted).unwrap();
            let took = started.elapsed();
            let found = end_in(&scan, client, server, own(accepted).id).and_then(|id| {
                let mut pids: Vec<Pid> = holders(&scan, id)?.iter().map(|h| h.pid).collect();
                pids.sort_by_key(|pid| pid.as_raw_pid());
                Ok((id, pids))
            });
            (found.map_err(|r| r.to_string()), took)
        }

        #[test]
        fn finds_this_process_holding_the_callers_end_of_its_own_connection() {
            let (_listener, caller, accepted) = connection();
            let (mine, theirs) = (own(&caller), own(&accepted));
            let (found, took) = pass(&caller, &accepted);
            assert_eq!(
                (
                    found,
                    (mine.local, mine.remote),
                    (theirs.local, theirs.remote),
                    mine.id < theirs.id,
                ),
                (
                    Ok((mine.id, vec![rustix::process::getpid()])),
                    (caller.local_addr().unwrap(), caller.peer_addr().unwrap()),
                    (
                        accepted.local_addr().unwrap(),
                        accepted.peer_addr().unwrap()
                    ),
                    true,
                ),
                "a pass over this user's processes took {took:?}"
            );
            assert!(
                took < Duration::from_secs(1),
                "a pass over this user's processes took {took:?}, past half its deadline"
            );
        }

        #[test]
        #[ignore = "signals processes; runs in make test-real ARGS=rust"]
        fn finds_a_child_that_inherited_the_callers_end_as_a_holder_beside_this_process() {
            bazhen_test_signal::require_sandbox().unwrap();
            let (_listener, caller, accepted) = connection();
            rustix::io::fcntl_setfd(&caller, rustix::io::FdFlags::empty()).unwrap();
            let mut child = Command::new("cat")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            rustix::io::fcntl_setfd(&caller, rustix::io::FdFlags::CLOEXEC).unwrap();
            let (found, _) = pass(&caller, &accepted);
            drop(child.stdin.take());
            let exited = child.wait().unwrap();
            let mut pids = vec![rustix::process::getpid(), Pid::from_child(&child)];
            pids.sort_by_key(|pid| pid.as_raw_pid());
            assert_eq!(
                (found, exited.success()),
                (Ok((own(&caller).id, pids)), true)
            );
        }
    }

    mod properties {
        use std::fmt::Write as _;

        use proptest::prelude::*;

        use super::super::*;
        use super::V6_CLIENT;

        /// `address` as the kernel writes it: each 32-bit word's native bytes as `%08X`.
        fn written(address: SocketAddr) -> String {
            let bytes = match address.ip() {
                IpAddr::V4(v4) => v4.octets().to_vec(),
                IpAddr::V6(v6) => v6.octets().to_vec(),
            };
            let host = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .fold(String::new(), |mut host, word| {
                    write!(host, "{:08X}", u32::from_ne_bytes(*word)).unwrap();
                    host
                });
            format!("{host}:{:04X}", address.port())
        }

        /// `row` as the kernel writes its line.
        fn line(slot: u32, row: Row) -> String {
            format!(
                "{slot:4}: {} {} {:02X} 00000000:00000000 00:00000000 00000000 {:5} {:8} {} 1 \
                 0000000000000000 20 0 0 10 -1",
                written(row.local),
                written(row.remote),
                row.state,
                row.uid,
                0,
                row.inode
            )
        }

        fn address() -> impl Strategy<Value = SocketAddr> {
            prop_oneof![
                (any::<[u8; 4]>(), any::<u16>())
                    .prop_map(|(ip, port)| SocketAddr::new(IpAddr::V4(ip.into()), port)),
                (any::<[u8; 16]>(), any::<u16>())
                    .prop_map(|(ip, port)| SocketAddr::new(IpAddr::V6(ip.into()), port)),
            ]
        }

        fn rows() -> impl Strategy<Value = Row> {
            (
                address(),
                address(),
                any::<u8>(),
                any::<u32>(),
                any::<u64>(),
            )
                .prop_map(|(local, remote, state, uid, inode)| Row {
                    local,
                    remote,
                    state,
                    uid,
                    inode,
                })
        }

        /// Where a connection's ends may be, written either way the tables write them, each with
        /// which end it is: the caller (0), the daemon (1), or some other socket (2).
        const POOL: [(&str, usize); 6] = [
            ("127.0.0.1:40000", 0),
            ("[::ffff:127.0.0.1]:40000", 0),
            ("127.0.0.1:7900", 1),
            ("[::ffff:127.0.0.1]:7900", 1),
            ("[::1]:40000", 2),
            ("127.0.0.2:7900", 2),
        ];

        fn pooled() -> impl Strategy<Value = (SocketAddr, usize)> {
            (0..POOL.len()).prop_map(|at| (POOL[at].0.parse().unwrap(), POOL[at].1))
        }

        /// A row over the pool, with the end each address is, in states and inodes that include a
        /// leftover's, of either of two owners.
        fn pooled_row() -> impl Strategy<Value = (Row, usize, usize)> {
            (
                pooled(),
                pooled(),
                prop_oneof![Just(0x01u8), Just(TIME_WAIT), Just(0x08u8)],
                1000u32..1002,
                0u64..3,
            )
                .prop_map(|((local, l), (remote, r), state, uid, inode)| {
                    let row = Row {
                        local,
                        remote,
                        state,
                        uid,
                        inode,
                    };
                    (row, l, r)
                })
        }

        /// A TCP socket whose ends are of one family, as one socket's are, with the flag that
        /// says which.
        fn mac_sockets() -> impl Strategy<Value = (TcpSocket, u8)> {
            let v4 = || {
                (any::<[u8; 4]>(), any::<u16>())
                    .prop_map(|(ip, port)| SocketAddr::new(IpAddr::V4(ip.into()), port))
            };
            let v6 = || {
                (any::<[u8; 16]>(), any::<u16>())
                    .prop_map(|(ip, port)| SocketAddr::new(IpAddr::V6(ip.into()), port))
            };
            let ends = prop_oneof![(v4(), v4(), Just(INI_IPV4)), (v6(), v6(), Just(INI_IPV6)),];
            (ends, 1u64.., 0..=MAC_TIME_WAIT).prop_map(|((local, remote, vflag), id, state)| {
                let socket = TcpSocket {
                    id,
                    local,
                    remote,
                    state,
                };
                (socket, vflag)
            })
        }

        proptest! {
            #[test]
            fn reads_back_every_tcp_socket_macos_describes_whatever_the_bytes_around_it(
                (socket, vflag) in mac_sockets(),
                background in proptest::collection::vec(any::<u8>(), SOCKET_FDINFO_SIZE),
            ) {
                let background: [u8; SOCKET_FDINFO_SIZE] = background.try_into().unwrap();
                let info = super::mac_socket::image(socket, vflag, &background);
                prop_assert_eq!(socket_ends(&info), Ok(Some(socket)));
            }

            #[test]
            fn reads_back_every_line_the_kernel_writes(slot in any::<u32>(), written in rows()) {
                prop_assert_eq!(row(&line(slot, written)), Some(written));
            }

            #[test]
            fn reads_a_line_with_anything_spliced_in_without_panicking(
                written in rows(),
                at in any::<prop::sample::Index>(),
                cut in 0usize..12,
                text in "[0-9A-F:é€ +-]{0,6}",
            ) {
                let line = line(0, written);
                let at = at.index(line.len());
                let end = (at + cut).min(line.len());
                let (head, tail) = (line.get(..at).unwrap(), line.get(end..).unwrap());
                let spliced = format!("{head}{text}{tail}");
                let _ = row(&spliced);
            }

            #[test]
            fn reads_an_address_of_the_right_length_in_bytes_but_not_digits_without_panicking(
                digits in "[0-9A-F]{32}",
                at in 0usize..32,
                wide in prop_oneof![Just("é"), Just("€")],
            ) {
                let end = (at + wide.len()).min(digits.len());
                let (head, tail) = (digits.get(..at).unwrap(), digits.get(end..).unwrap());
                let local = format!("{head}{wide}{tail}:C75C");
                let line = V6_CLIENT.replacen("00000000000000000000000001000000:C75C", &local, 1);
                prop_assert_eq!(row(&line), None);
            }

            #[test]
            fn finds_an_end_only_where_one_live_socket_joins_caller_to_daemon(
                rows in proptest::collection::vec(pooled_row(), 0..12),
                (client, _) in pooled().prop_filter("the caller", |(_, end)| *end == 0),
                (server, _) in pooled().prop_filter("the daemon", |(_, end)| *end == 1),
            ) {
                let ends: BTreeSet<(u32, u64)> = rows
                    .iter()
                    .filter(|(r, l, rr)| *l == 0 && *rr == 1 && r.state != 0x06 && r.inode != 0)
                    .map(|(r, ..)| (r.uid, r.inode))
                    .collect();
                let expected = match ends.into_iter().collect::<Vec<_>>()[..] {
                    [] => End::Gone,
                    [(uid, inode)] => End::Live { uid, inode },
                    _ => End::Ambiguous,
                };
                let rows = rows.into_iter().map(|(r, ..)| r);
                prop_assert_eq!(end_of(rows, client, server), expected);
            }
        }
    }
}
