//! One HTTP/1.1 request to the daemon and its whole reply, over its socket as the CLI sends one,
//! or over TCP as a browser does.

use std::fmt::Write as _;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use bazhen_client::Limits;
use bazhen_client::framing;
use bazhen_protocol::daemon::ErrorResponse;
use serde::de::DeserializeOwned;

use super::{BOUND, Res};

const LIMITS: Limits = Limits {
    head: 64 * 1024,
    body: 16 * 1024 * 1024,
    chunked: true,
};

/// Where a client reaches the daemon.
#[derive(Debug, Clone)]
pub(crate) enum Via {
    Socket(PathBuf),
    /// The daemon's port on 127.0.0.1.
    Tcp(u16),
}

impl Via {
    /// The Host a client of this transport names when it names none of its own.
    pub(crate) fn host(&self) -> String {
        match self {
            Self::Socket(_) => "localhost".to_owned(),
            Self::Tcp(port) => format!("127.0.0.1:{port}"),
        }
    }

    pub(crate) fn connect(&self) -> Res<Conn> {
        let conn = match self {
            Self::Socket(path) => Conn::Unix(UnixStream::connect(path)?),
            Self::Tcp(port) => Conn::Tcp(TcpStream::connect(("127.0.0.1", *port))?),
        };
        conn.bound()?;
        Ok(conn)
    }
}

/// A connection over either transport.
#[derive(Debug)]
pub(crate) enum Conn {
    Unix(UnixStream),
    Tcp(TcpStream),
}

impl Conn {
    /// Bounds each read and write, so a daemon that stops answering fails the test, not hangs it.
    fn bound(&self) -> io::Result<()> {
        match self {
            Self::Unix(s) => {
                s.set_read_timeout(Some(BOUND))?;
                s.set_write_timeout(Some(BOUND))
            }
            Self::Tcp(s) => {
                s.set_read_timeout(Some(BOUND))?;
                s.set_write_timeout(Some(BOUND))
            }
        }
    }

    /// Bounds each read by `turn`, so a reader can let a writer in between them.
    pub(crate) fn reads_within(&self, turn: Duration) -> io::Result<()> {
        match self {
            Self::Unix(s) => s.set_read_timeout(Some(turn)),
            Self::Tcp(s) => s.set_read_timeout(Some(turn)),
        }
    }

    /// Lets reads wait as long as the peer keeps the connection open.
    pub(crate) fn unbounded_reads(&self) -> io::Result<()> {
        match self {
            Self::Unix(s) => s.set_read_timeout(None),
            Self::Tcp(s) => s.set_read_timeout(None),
        }
    }

    pub(crate) fn try_clone(&self) -> io::Result<Self> {
        Ok(match self {
            Self::Unix(s) => Self::Unix(s.try_clone()?),
            Self::Tcp(s) => Self::Tcp(s.try_clone()?),
        })
    }

    /// Ends the connection both ways, waking a read blocked on it from another thread.
    pub(crate) fn shutdown(&self) {
        let _ = match self {
            Self::Unix(s) => s.shutdown(Shutdown::Both),
            Self::Tcp(s) => s.shutdown(Shutdown::Both),
        };
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Unix(s) => s.read(buf),
            Self::Tcp(s) => s.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Unix(s) => s.write(buf),
            Self::Tcp(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Unix(s) => s.flush(),
            Self::Tcp(s) => s.flush(),
        }
    }
}

/// A reply, whole.
#[derive(Debug, Clone)]
pub(crate) struct Reply {
    pub(crate) status: u16,
    head: String,
    pub(crate) body: Vec<u8>,
}

impl Reply {
    /// The header's value when it came exactly once.
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        framing::header(&self.head, name)
    }

    /// The body as `T`, from a reply that succeeded.
    pub(crate) fn json<T: DeserializeOwned>(&self) -> Res<T> {
        if self.status != 200 {
            return Err(format!("answered {}: {}", self.status, self.text()).into());
        }
        serde_json::from_slice(&self.body)
            .map_err(|e| format!("{e}, reading {}", self.text()).into())
    }

    /// The body as the daemon's error, from a reply that didn't succeed.
    pub(crate) fn error(&self) -> Res<ErrorResponse> {
        if self.status == 200 {
            return Err(format!("succeeded: {}", self.text()).into());
        }
        serde_json::from_slice(&self.body)
            .map_err(|e| format!("{e}, reading {}", self.text()).into())
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// A read that outran its bound, said as one. Linux reports it as `WouldBlock`, "Resource
/// temporarily unavailable", which reads as a resource limit the test hit.
fn unanswered(error: io::Error, within: Duration) -> Box<dyn std::error::Error + Send + Sync> {
    match error.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
            format!("no answer within {within:?}").into()
        }
        _ => error.into(),
    }
}

/// Sends `method path` with `headers` and `body`, then reads the reply to the end of the
/// connection.
pub(crate) fn request(
    via: &Via,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Res<Reply> {
    request_within(via, method, path, headers, body, BOUND)
}

/// As `request`, each read of the reply waiting up to `within`: for a route that does real work
/// before it answers.
pub(crate) fn request_within(
    via: &Via,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    within: Duration,
) -> Res<Reply> {
    let mut conn = via.connect()?;
    conn.reads_within(within)?;
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n",
        body.len()
    );
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        write!(head, "Host: {}\r\n", via.host())?;
    }
    for (name, value) in headers {
        write!(head, "{name}: {value}\r\n")?;
    }
    head.push_str("\r\n");
    conn.write_all(head.as_bytes())?;
    conn.write_all(body)?;
    let mut response = Vec::new();
    conn.read_to_end(&mut response)
        .map_err(|e| unanswered(e, within))?;
    let (head, _) = framing::split_head(&response)
        .ok_or_else(|| format!("{method} {path}: no reply head in {response:?}"))?;
    let status = framing::status(head).ok_or_else(|| format!("{method} {path}: {head}"))?;
    let body = framing::body(&response, LIMITS)
        .ok_or_else(|| format!("{method} {path}: a body cut short"))?;
    Ok(Reply {
        status,
        head: head.to_owned(),
        body,
    })
}

#[test]
fn says_a_reply_that_never_comes_is_no_answer_within_its_bound() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let silent = std::thread::spawn(move || -> io::Result<()> {
        let (mut conn, _) = listener.accept()?;
        let mut sink = [0; 1024];
        while conn.read(&mut sink)? > 0 {}
        Ok(())
    });
    let asked = request_within(
        &Via::Tcp(port),
        "GET",
        "/v1/health",
        &[],
        b"",
        Duration::from_millis(200),
    );
    assert_eq!(
        asked.map(|reply| reply.status).map_err(|e| e.to_string()),
        Err("no answer within 200ms".to_owned())
    );
    silent.join().unwrap().unwrap();
}
