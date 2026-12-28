//! Whether a server elsewhere is there and is the right one. Every connection to it goes through
//! here: none is made while that isn't known, and all are cut at once when it no longer is.

use std::io;
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::api::{Link, connected};

#[derive(Default)]
struct Way {
    /// Where the server is, while it is known to be the right one.
    found: Option<SocketAddr>,
    /// How often it was found, so what fails on an older way doesn't shut a newer one.
    turn: u64,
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

    /// Lets connections through to `at`, which was just seen to be the right server and said `info`
    /// of itself. Gives back what [`Self::lost`] takes.
    pub(crate) fn open(&self, at: SocketAddr, info: Option<String>) -> u64 {
        let mut way = self.way();
        way.cut();
        way.found = Some(at);
        way.info = info;
        way.turn += 1;
        way.turn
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
        let (at, turn) = {
            let way = self.way();
            (way.found.ok_or_else(away)?, way.turn)
        };
        let made = connected(&at).and_then(|stream| Ok((stream.try_clone()?, stream)));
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
        for (_, stream) in self.links.drain(..) {
            // One that its other end closed is as good as cut.
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::net::TcpListener;

    use super::*;

    fn server() -> (TcpListener, SocketAddr) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
        (server, at)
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
        let turn = gate.open(at, None);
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
        gate.open(at, None);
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
        gate.open(at, None);
        let old = gate.link().unwrap();
        gate.open(at, None);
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
        gate.open(at, None);
        let open = gate.link().unwrap();
        // One that was never taken would be reset with its listener, which isn't the gate's doing.
        let _taken = server.accept().unwrap();
        drop(server);
        assert!(gate.link().is_err());
        assert!(is_cut(&open));
    }

    #[test]
    fn says_what_the_server_that_is_there_said_until_the_screen_is_there() {
        let (_server, at) = server();
        let gate = Gate::default();
        let turn = gate.open(at, Some("old".to_owned()));
        assert_eq!(gate.info(), Some("old".to_owned()));
        assert_eq!(gate.turn(), Some(turn));
        gate.lost(turn);
        assert_eq!((gate.info(), gate.turn()), (None, None));
        assert_ne!(gate.open(at, Some("new".to_owned())), turn);
        assert_eq!(gate.info(), Some("new".to_owned()));
        gate.shown();
        assert_eq!(gate.info(), None);
        gate.open(at, Some("newer".to_owned()));
        assert_eq!(gate.info(), None);
    }

    #[test]
    fn forgets_a_connection_that_is_over() {
        let (_server, at) = server();
        let gate = Arc::new(Gate::default());
        gate.open(at, None);
        let kept = gate.link().unwrap();
        drop(gate.link().unwrap());
        assert_eq!(gate.way().links.len(), 1);
        drop(kept);
        assert_eq!(gate.way().links.len(), 0);
    }
}
