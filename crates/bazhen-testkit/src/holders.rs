//! Ends the terminals a daemon left, each by its holder's own protocol: a holder runs on after its
//! daemon, as a terminal should, so a run that stopped its daemon still has them to close.

use std::fs;
use std::io::{self, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_holder_proto::body::{HelloRequest, Versions};
use bazhen_holder_proto::{Request, RequestId};

use crate::Error;

/// How long a holder may take, in all, to hang up once asked to close.
const CLOSE_WITHIN: Duration = Duration::from_secs(10);

/// The socket of each holder the daemon on `home` binds, as its holder runtime places them.
pub fn holder_sockets(home: &Path) -> Vec<PathBuf> {
    let dir =
        bazhen_client::paths::holders_dir(&home.join("run"), rustix::process::getuid().as_raw());
    let mut sockets: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "sock"))
        .collect();
    sockets.sort();
    sockets
}

/// Ends the terminal of the holder at `socket` by its protocol and waits for it to hang up:
/// nothing is signalled. A holder answers a connection's requests in order, so `close` follows
/// `hello` unanswered. `Ok(false)` when no holder listens there: none ever did, or one that died
/// left its socket behind.
///
/// # Errors
///
/// When a holder answered but didn't hang up within ten seconds in all, however much it went on
/// writing, or the connection broke.
pub fn close_holder(socket: &Path) -> Result<bool, Error> {
    let mut conn = match UnixStream::connect(socket) {
        Ok(conn) => conn,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
            ) =>
        {
            return Ok(false);
        }
        Err(e) => return Err(Error::at(socket)(e)),
    };
    let hello = Request::Hello {
        id: RequestId(1),
        body: HelloRequest {
            protocol: Versions::spoken(),
            writer: None,
        },
    };
    let encode = |request: Request| {
        request
            .encode()
            .map_err(|e| Error::Failed(format!("{}: {e}", socket.display())))
    };
    let mut asked = encode(hello)?;
    asked.extend(encode(Request::Close { id: RequestId(2) })?);
    let deadline = Instant::now() + CLOSE_WITHIN;
    conn.write_all(&asked).map_err(Error::at(socket))?;
    // A read's timeout counts from that read, so each gets only what is left of the whole wait.
    let mut chunk = [0_u8; 4096];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::Failed(format!(
                "{} didn't close within {} s",
                socket.display(),
                CLOSE_WITHIN.as_secs()
            )));
        }
        conn.set_read_timeout(Some(left))
            .map_err(Error::at(socket))?;
        match conn.read(&mut chunk) {
            Ok(0) => return Ok(true),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(Error::io(format!("{} didn't close", socket.display()))(e)),
        }
    }
}

/// Ends every holder still answering under `home`, each by its protocol and all at once, so the
/// whole wait is one holder's.
///
/// # Errors
///
/// Once every holder has been tried, naming each that answered but didn't close.
pub fn close_holders_under(home: &Path) -> Result<(), Error> {
    let sockets = holder_sockets(home);
    let left: Vec<String> = thread::scope(|scope| {
        let closing: Vec<_> = sockets
            .iter()
            .map(|socket| (socket, scope.spawn(|| close_holder(socket))))
            .collect();
        closing
            .into_iter()
            .filter_map(|(socket, closed)| match closed.join() {
                Ok(Ok(_)) => None,
                Ok(Err(e)) => Some(e.to_string()),
                Err(_) => Some(format!("closing {} panicked", socket.display())),
            })
            .collect()
    });
    if left.is_empty() {
        Ok(())
    } else {
        Err(Error::Failed(format!(
            "{} holder(s) under {} didn't close: {}",
            left.len(),
            home.display(),
            left.join("; ")
        )))
    }
}
