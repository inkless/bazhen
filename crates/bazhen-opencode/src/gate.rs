//! Whether a server elsewhere is there and is the right one. Every connection to it goes through
//! here: none is made while that isn't known, and all are cut at once when it no longer is.
//!
//! What leads there may close each connection after one answer, so none can be asked who it leads to
//! before it is used. So one stream, on which the server was seen to be the right one, is held open.
//! A connection made before that stream is seen to be open still was taken by the same program: what
//! leads there has to keep its port until its streams have ended, and one server for its whole life.

use std::io::{self, Read as _};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rustix::net::{RecvFlags, recv};

use crate::api::{Link, connected};

/// How long what came on the held stream may take to be read, before its end can be seen.
const READ: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Way {
    /// Where the server is, while it is known to be the right one.
    found: Option<SocketAddr>,
    /// How often it was found, so what fails on an older way doesn't shut a newer one.
    turn: u64,
    /// The stream that shows who answers there, while the server is found.
    held: Option<Arc<TcpStream>>,
    /// The connections made on this way.
    links: Vec<(u64, TcpStream)>,
    /// The number the next connection gets.
    next: u64,
    /// What the server said of itself when it was found.
    info: Option<String>,
    /// Whether opencode's screen is there.
    is_shown: bool,
}

#[derive(Default)]
pub(crate) struct Gate(Mutex<Way>);

/// One connection's place among those the gate cuts, given back when dropped.
pub(crate) struct Pass {
    gate: Arc<Gate>,
    turn: u64,
    link: u64,
}

impl Pass {
    pub(crate) fn lost(&self) {
        self.gate.lost(self.turn);
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        self.gate.way().links.retain(|(link, _)| *link != self.link);
    }
}

impl Gate {
    fn way(&self) -> MutexGuard<'_, Way> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets connections through to `at`, which said `info` of itself, for as long as `held` is
    /// open: a stream from there, on which it was seen to be the right server. Gives back what
    /// [`Self::lost`] takes.
    pub(crate) fn open(
        self: &Arc<Self>,
        at: SocketAddr,
        info: Option<String>,
        held: TcpStream,
    ) -> u64 {
        let held = Arc::new(held);
        let mut way = self.way();
        way.cut();
        way.found = Some(at);
        way.held = Some(Arc::clone(&held));
        way.info = info;
        way.turn += 1;
        let turn = way.turn;
        drop(way);
        let gate = Arc::clone(self);
        thread::spawn(move || {
            // What it says is read elsewhere. Unread, it would hide the end.
            let mut some = [0; 4096];
            loop {
                match (&*held).read(&mut some) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            gate.lost(turn);
        });
        turn
    }

    /// Lets nothing through any more and cuts what is open, unless the server was found anew since
    /// `turn`.
    pub(crate) fn lost(&self, turn: u64) {
        let mut way = self.way();
        if way.turn == turn {
            way.found = None;
            way.info = None;
            way.cut();
        }
    }

    /// What the server that is there now said of itself when it was found, for a screen that starts.
    /// None once the screen is there: then that is the server's to say.
    pub(crate) fn info(&self) -> Option<String> {
        let way = self.way();
        way.info.clone().filter(|_| !way.is_shown)
    }

    pub(crate) fn shown(&self) {
        self.way().is_shown = true;
    }

    pub(crate) fn is_shown(&self) -> bool {
        self.way().is_shown
    }

    /// Which finding of the server lets connections through now, if one does.
    pub(crate) fn turn(&self) -> Option<u64> {
        let way = self.way();
        way.found.map(|_| way.turn)
    }

    /// A new connection. One that can't be made shuts the gate.
    pub(crate) fn link(self: &Arc<Self>) -> io::Result<Link> {
        let away = || io::Error::new(io::ErrorKind::NotConnected, "the server is not found");
        let (at, turn, held) = {
            let way = self.way();
            let held = way.held.clone().ok_or_else(away)?;
            (way.found.ok_or_else(away)?, way.turn, held)
        };
        let made = proven(&held, || connected(&at)).and_then(|made| match made {
            Some(stream) => Ok((stream.try_clone()?, stream)),
            None => Err(away()),
        });
        let (cut, stream) = made.inspect_err(|_| self.lost(turn))?;
        let mut way = self.way();
        // It may have been lost while this was made.
        if way.turn != turn || way.found.is_none() {
            return Err(away());
        }
        let link = way.next;
        way.next += 1;
        way.links.push((link, cut));
        drop(way);
        let pass = Pass {
            gate: Arc::clone(self),
            turn,
            link,
        };
        Ok(Link::through(stream, at, pass))
    }
}

impl Way {
    fn cut(&mut self) {
        // One that its other end closed is as good as cut.
        if let Some(held) = self.held.take() {
            let _ = held.shutdown(Shutdown::Both);
        }
        for (_, stream) in self.links.drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

/// What `connect` makes, if `held` is open once it is made: seen sooner, that would say nothing of
/// who took the connection.
fn proven<T>(held: &TcpStream, connect: impl FnOnce() -> io::Result<T>) -> io::Result<Option<T>> {
    let made = connect()?;
    Ok(is_open(held).then_some(made))
}

/// Whether the other end of `held` has it open still. An end can't be seen behind what came before
/// it, so that is left to whoever reads it first.
fn is_open(held: &TcpStream) -> bool {
    let by = Instant::now() + READ;
    loop {
        match recv(held, &mut [0; 1], RecvFlags::PEEK | RecvFlags::DONTWAIT) {
            Err(rustix::io::Errno::AGAIN) => return true,
            Err(rustix::io::Errno::INTR) => {}
            Ok((_, 1..)) if Instant::now() < by => thread::sleep(Duration::from_millis(1)),
            Ok(_) | Err(_) => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::net::TcpListener;

    use super::*;

    fn server() -> (TcpListener, SocketAddr) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
        (server, at)
    }

    /// A stream the gate holds, and its other end.
    fn held() -> (TcpStream, TcpStream) {
        let (server, at) = server();
        let held = TcpStream::connect(at).unwrap();
        (held, server.accept().unwrap().0)
    }

    /// Opens `gate` to `at`, for as long as what this gives back is kept.
    fn opened(gate: &Arc<Gate>, at: SocketAddr, info: Option<&str>) -> (u64, TcpStream) {
        let (held, end) = held();
        (gate.open(at, info.map(str::to_owned), held), end)
    }

    /// Whether `link` was cut, seen by its own reader.
    fn is_cut(link: &Link) -> bool {
        // A Mac sets no timeout on one that was cut.
        link.set_nonblocking(true).unwrap();
        matches!((&**link).read(&mut [0]), Ok(0))
    }

    #[test]
    fn makes_no_connection_until_the_server_is_found_and_none_once_it_is_lost() {
        let (server, at) = server();
        server.set_nonblocking(true).unwrap();
        let gate = Arc::new(Gate::default());
        assert!(gate.link().is_err());
        let (turn, _end) = opened(&gate, at, None);
        assert!(gate.link().is_ok());
        assert!(server.accept().is_ok());
        gate.lost(turn);
        assert!(gate.link().is_err());
        assert!(server.accept().is_err(), "it connected all the same");
    }

    #[test]
    fn cuts_every_connection_when_one_shows_that_the_server_is_lost() {
        let (_server, at) = server();
        let gate = Arc::new(Gate::default());
        let _end = opened(&gate, at, None);
        let (one, other) = (gate.link().unwrap(), gate.link().unwrap());
        assert!(!is_cut(&other));
        one.lost();
        assert!(is_cut(&one) && is_cut(&other));
        assert!(gate.link().is_err());
    }

    #[test]
    fn keeps_a_newer_way_open_when_a_connection_of_an_older_one_fails() {
        let (_server, at) = server();
        let gate = Arc::new(Gate::default());
        let _end = opened(&gate, at, None);
        let old = gate.link().unwrap();
        let _end = opened(&gate, at, None);
        assert!(is_cut(&old), "the way before it is cut");
        let new = gate.link().unwrap();
        old.lost();
        assert!(!is_cut(&new));
        assert!(gate.link().is_ok());
    }

    #[test]
    fn shuts_when_a_connection_can_not_be_made() {
        let (server, at) = server();
        let gate = Arc::new(Gate::default());
        let _end = opened(&gate, at, None);
        let open = gate.link().unwrap();
        // One that was never taken would be reset with its listener, which isn't the gate's doing.
        let _taken = server.accept().unwrap();
        drop(server);
        assert!(gate.link().is_err());
        assert!(is_cut(&open));
    }

    #[test]
    fn sees_a_held_stream_open_until_it_ends_also_behind_what_nobody_read() {
        let (stream, mut end) = held();
        assert!(is_open(&stream));
        end.write_all(b"data: {}\n").unwrap();
        thread::scope(|both| {
            let seen = both.spawn(|| is_open(&stream));
            thread::sleep(Duration::from_millis(50));
            (&stream).read_exact(&mut [0; 9]).unwrap();
            assert!(seen.join().unwrap(), "what came was taken for its end");
        });
        end.write_all(b"data: {}\n").unwrap();
        // A Mac brings an end over a moment after it was made, but before a connection made after it.
        let (server, at) = server();
        let ends = |stream: &TcpStream, end: TcpStream| {
            drop(end);
            let made = proven(stream, || TcpStream::connect(at)).unwrap();
            server.accept().unwrap();
            made.is_none()
        };
        let behind = ends(&stream, end);
        // Ten lots of 1,000, every other one beside busy threads. A round takes about three ports, and
        // a Mac gives each out again half a minute after its end, so the lots stand apart.
        let missed: Vec<(u32, u32)> = (0..10)
            .flat_map(|lot| {
                if lot > 0 {
                    thread::sleep(Duration::from_secs(35));
                }
                let over = std::sync::atomic::AtomicBool::new(false);
                thread::scope(|all| {
                    for _ in 0..(lot % 2) * 6 {
                        all.spawn(|| {
                            while !over.load(std::sync::atomic::Ordering::Relaxed) {
                                std::hint::spin_loop();
                            }
                        });
                    }
                    let missed: Vec<(u32, u32)> = (0..1000)
                        .filter(|_| {
                            let (stream, end) = held();
                            !ends(&stream, end)
                        })
                        .map(|n| (lot, n))
                        .collect();
                    over.store(true, std::sync::atomic::Ordering::Relaxed);
                    missed
                })
            })
            .collect();
        let busy = missed.iter().filter(|(lot, _)| lot % 2 == 1).count();
        assert!(
            behind && missed.is_empty(),
            "ends not seen: {} of 10000, {busy} of them beside busy threads, first {:?}; \
             seen behind what came: {behind}",
            missed.len(),
            missed.first()
        );
    }

    #[test]
    fn takes_no_connection_during_whose_making_the_held_stream_ended() {
        let (stream, end) = held();
        assert_eq!(proven(&stream, || Ok(1)).unwrap(), Some(1));
        let ends = || {
            drop(end);
            // Until the end has come here.
            stream.peek(&mut [0])?;
            Ok(2)
        };
        assert_eq!(proven(&stream, ends).unwrap(), None);
    }

    /// The gate's own reader finds the end as well, and mostly sooner than a connection is made. The
    /// one that is made sooner is what this is about, so it is tried often.
    #[test]
    fn makes_no_connection_once_the_stream_it_holds_has_ended() {
        let (server, at) = server();
        server.set_nonblocking(true).unwrap();
        for n in 0..500 {
            let gate = Arc::new(Gate::default());
            let (_, mut end) = opened(&gate, at, None);
            end.write_all(&b":\n".repeat(n % 5 * 1024)).unwrap();
            drop(end);
            assert!(gate.link().is_err(), "it connected at try {n}");
            // Those that wait to be taken would soon be too many.
            while server.accept().is_ok() {}
        }
    }

    #[test]
    fn says_what_the_server_that_is_there_said_until_the_screen_is_there() {
        let (_server, at) = server();
        let gate = Arc::new(Gate::default());
        let (turn, _end) = opened(&gate, at, Some("old"));
        assert_eq!(gate.info(), Some("old".to_owned()));
        assert_eq!(gate.turn(), Some(turn));
        gate.lost(turn);
        assert_eq!((gate.info(), gate.turn()), (None, None));
        let (newer, _end) = opened(&gate, at, Some("new"));
        assert_ne!(newer, turn);
        assert_eq!(gate.info(), Some("new".to_owned()));
        gate.shown();
        assert_eq!(gate.info(), None);
        let _end = opened(&gate, at, Some("newer"));
        assert_eq!(gate.info(), None);
    }

    #[test]
    fn forgets_a_connection_that_is_over() {
        let (_server, at) = server();
        let gate = Arc::new(Gate::default());
        let _end = opened(&gate, at, None);
        let kept = gate.link().unwrap();
        drop(gate.link().unwrap());
        assert_eq!(gate.way().links.len(), 1);
        drop(kept);
        assert_eq!(gate.way().links.len(), 0);
    }
}
