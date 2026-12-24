//! What the fake model APIs share: a loopback HTTP server that answers each request in one reply
//! and keeps the bodies it was asked to, and the markers in a prompt that pick a reply.

use std::fmt::Write as _;
use std::io::{self, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bazhen_client::framing::{self, Framing, Limits};
use serde_json::Value;

use crate::Error;

const IDLE: Duration = Duration::from_secs(60);

/// A fake serving on a free loopback port until it is dropped.
#[derive(Debug)]
pub(crate) struct Server {
    url: String,
    pub(crate) address: SocketAddr,
    requests: Arc<Mutex<Vec<String>>>,
    stopping: Arc<AtomicBool>,
    accepting: Option<JoinHandle<()>>,
}

impl Server {
    /// Starts `what` on a free loopback port, answering a request for a path with a body with
    /// `answer`, which keeps the bodies it means to.
    pub(crate) fn start(
        what: &'static str,
        answer: fn(&str, &[u8], &Mutex<Vec<String>>) -> Reply,
    ) -> Result<Self, Error> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(Error::io(what))?;
        let address = listener.local_addr().map_err(Error::io(what))?;
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stopping = Arc::new(AtomicBool::new(false));
        let accepting = {
            let (requests, stopping) = (Arc::clone(&requests), Arc::clone(&stopping));
            thread::spawn(move || accept(&listener, answer, &requests, &stopping))
        };
        Ok(Self {
            url: format!("http://{address}"),
            address,
            requests,
            stopping,
            accepting: Some(accepting),
        })
    }

    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    /// Every body kept so far, in the order they came.
    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for Server {
    /// Stops accepting connections; one already open is answered all the same.
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        // Wakes the accept, which then sees it is stopping. One that can't be woken is left to
        // end with the process rather than waited on for ever.
        let woken = TcpStream::connect(self.address).is_ok();
        if let Some(accepting) = self.accepting.take()
            && woken
        {
            let _ = accepting.join();
        }
    }
}

fn accept(
    listener: &TcpListener,
    answer: fn(&str, &[u8], &Mutex<Vec<String>>) -> Reply,
    requests: &Arc<Mutex<Vec<String>>>,
    stopping: &AtomicBool,
) {
    for conn in listener.incoming() {
        if stopping.load(Ordering::SeqCst) {
            return;
        }
        match conn {
            Ok(conn) => {
                let requests = Arc::clone(requests);
                thread::spawn(move || serve(conn, answer, &requests));
            }
            // Out of descriptors, say: let some close rather than spin.
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// Answers the one request on `conn`, then hangs up: each reply says it closes the connection.
fn serve(
    mut conn: TcpStream,
    answer: fn(&str, &[u8], &Mutex<Vec<String>>) -> Reply,
    requests: &Mutex<Vec<String>>,
) -> io::Result<()> {
    conn.set_read_timeout(Some(IDLE))?;
    let Some((path, body)) = read_request(&mut conn)? else {
        return Ok(());
    };
    let reply = answer(&path, &body, requests);
    thread::sleep(reply.delay);
    // One write, so no part of the reply waits on the ACK of another.
    let whole = format!(
        "HTTP/1.1 {}\r\ncontent-type: {}\r\ncontent-length: {}\r\ncache-control: no-cache\r\n\
         connection: close\r\n\r\n{}",
        reply.status,
        reply.content_type,
        reply.body.len(),
        reply.body
    );
    conn.write_all(whole.as_bytes())?;
    conn.flush()
}

/// One HTTP/1.1 request's path, less its query, and its body, its chunks joined if it sent them;
/// `None` if the peer hung up before sending any. Where it ends, and what its head and body are, is
/// bazhen-client's framing's to say, as for the daemon's replies.
fn read_request(conn: &mut TcpStream) -> io::Result<Option<(String, Vec<u8>)>> {
    let limits = Limits {
        head: 64 << 10,
        body: 64 << 20,
        chunked: true,
    };
    let refused = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_owned());
    let mut framing = Framing::new(limits);
    let mut bytes = Vec::new();
    let mut chunk = vec![0; 64 << 10];
    let end = loop {
        if let Some(end) = framing.end_of(&bytes) {
            break end;
        }
        match conn.read(&mut chunk)? {
            0 if bytes.is_empty() => return Ok(None),
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => bytes.extend_from_slice(chunk.get(..n).unwrap_or_default()),
        }
    };
    let request = bytes.get(..end).unwrap_or_default();
    let (head, _) = framing::split_head(request).ok_or_else(|| refused("no head"))?;
    if head.len() > limits.head {
        return Err(refused("a head over its limit"));
    }
    if framing::content_length(head).is_some_and(|n| n > limits.body) {
        return Err(refused("a body over its limit"));
    }
    let body = framing::body(request, limits).ok_or_else(|| refused("bad chunks"))?;
    let target = head.split(' ').nth(1).unwrap_or_default();
    let path = target.split('?').next().unwrap_or_default().to_owned();
    Ok(Some((path, body)))
}

/// What a fake sends back, and how long it waits first.
#[derive(Debug)]
pub(crate) struct Reply {
    pub(crate) status: &'static str,
    pub(crate) content_type: &'static str,
    pub(crate) body: String,
    pub(crate) delay: Duration,
}

impl Reply {
    pub(crate) fn json(status: &'static str, body: &Value) -> Self {
        Self {
            status,
            content_type: "application/json",
            body: body.to_string(),
            delay: Duration::ZERO,
        }
    }

    /// `events` as a 200 server-sent event stream, each named by its `type`.
    pub(crate) fn events(events: &[Value]) -> Self {
        Self {
            status: "200 OK",
            content_type: "text/event-stream",
            body: events.iter().fold(String::new(), |mut body, event| {
                let name = event
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let _ = write!(body, "event: {name}\ndata: {event}\n\n");
                body
            }),
            delay: Duration::ZERO,
        }
    }

    /// This reply, sent after the first `[[fake:slow:<ms>]]` in `prompt` with digits alone.
    pub(crate) fn slowed_by(mut self, prompt: &str) -> Self {
        self.delay = Duration::from_millis(
            markers(prompt, "slow")
                .into_iter()
                .find(|ms| ms.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|ms| ms.parse().ok())
                .unwrap_or(0),
        );
        self
    }
}

/// The argument of each `[[fake:<kind>:<argument>]]` in `text`, in order: an argument holds no
/// `]` and is never empty.
pub(crate) fn markers<'a>(text: &'a str, kind: &str) -> Vec<&'a str> {
    let opening = format!("[[fake:{kind}:");
    let mut found = Vec::new();
    let mut from = 0;
    // As a regex would: an opening inside a marker already found is part of its argument.
    while let Some(at) = text.get(from..).and_then(|rest| rest.find(&opening)) {
        let start = from + at + opening.len();
        let argument = text
            .get(start..)
            .and_then(|rest| rest.get(..rest.find(']')?))
            .filter(|argument| !argument.is_empty())
            .filter(|argument| {
                text.get(start + argument.len()..)
                    .is_some_and(|rest| rest.starts_with("]]"))
            });
        match argument {
            Some(argument) => {
                found.push(argument);
                from = start + argument.len() + 2;
            }
            None => from += at + 1,
        }
    }
    found
}

/// How many tokens the latest `[[fake:holds:<tokens>]]` in `text` has the context hold.
pub(crate) fn held(text: &str) -> Option<u64> {
    markers(text, "holds").last()?.parse().ok()
}

/// A fresh id, unique in this process, for a message, a response or a tool call.
pub(crate) fn next_id(prefix: &str) -> String {
    static IDS: AtomicU64 = AtomicU64::new(0);
    format!(
        "{prefix}_fake{:06}",
        IDS.fetch_add(1, Ordering::Relaxed) + 1
    )
}

/// Keeps `body` among `requests`.
pub(crate) fn keep(requests: &Mutex<Vec<String>>, body: &str) {
    requests
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(body.to_owned());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nothing(_: &str, _: &[u8], _: &Mutex<Vec<String>>) -> Reply {
        Reply::json("404 Not Found", &serde_json::json!({}))
    }

    #[test]
    fn finds_markers_whose_argument_is_closed_and_not_empty_as_a_regex_would() {
        let text = "[[fake:bash:a]] [[fake:bash:]] [[fake:bash:b] c]] [[fake:bash:d]]";
        assert_eq!(markers(text, "bash"), ["a", "d"]);
        assert_eq!(
            markers("[[fake:bash:a [[fake:bash:b]]", "bash"),
            ["a [[fake:bash:b"]
        );
    }

    #[test]
    fn stops_accepting_once_dropped() {
        let server = Server::start("a fake", nothing).unwrap();
        let address = server.address;
        drop(server);
        assert_eq!(
            TcpStream::connect(address).map_err(|e| e.kind()).err(),
            Some(io::ErrorKind::ConnectionRefused)
        );
    }
}
