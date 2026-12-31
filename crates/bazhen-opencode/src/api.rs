//! Requests to an agent's opencode server, over loopback TCP.

use std::fmt;
use std::io::{self, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::ops::Deref;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bazhen_client::Limits;
use bazhen_client::framing::{self, Framing};
use serde_json::Value;

use crate::gate::{Gate, Pass};
use crate::plain::one_line;

/// Longer than the server takes to answer what is asked of it here.
const ANSWERED: Duration = Duration::from_secs(30);

const LIMITS: Limits = Limits {
    head: 64 << 10,
    body: 16 << 20,
    chunked: true,
};

/// Of a server elsewhere that is asked about one session or folder: far more than it has to say.
const LITTLE: Limits = Limits {
    body: 256 << 10,
    ..LIMITS
};

/// The most of a refusal's text that is told.
const WHY_MAX: usize = 300;

/// Why a request got no answer to use.
#[derive(Debug)]
pub enum ApiError {
    /// The server answered with a status that isn't a success.
    Status {
        path: String,
        status: u16,
        why: String,
    },
    /// The server couldn't be reached, or stopped answering.
    Io(io::Error),
    /// It answered with what can't be read, or it couldn't be asked.
    Failed(String),
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Status { path, status, why } => {
                write!(f, "opencode answered {status} to {path}: {why}")
            }
            Self::Io(source) => write!(f, "opencode's server did not answer: {source}"),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for ApiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(source) => Some(source),
            Self::Status { .. } | Self::Failed(_) => None,
        }
    }
}

/// How a server is reached.
enum Way {
    /// At one address, for good.
    At(SocketAddr),
    /// Where it was found last, for as long as the gate is open.
    Gate(Arc<Gate>),
}

pub(crate) struct Api {
    way: Way,
    authorization: Option<String>,
    /// When all that is asked has to be answered, each by its own time all the same.
    by: Option<Instant>,
    limits: Limits,
}

/// A connection to the server, which the gate it came through can cut.
pub(crate) struct Link {
    stream: TcpStream,
    pub(crate) at: SocketAddr,
    pass: Option<Pass>,
}

impl Link {
    pub(crate) fn through(stream: TcpStream, at: SocketAddr, pass: Pass) -> Self {
        Self {
            stream,
            at,
            pass: Some(pass),
        }
    }

    /// Shuts the gate this came through: what answers here isn't the server it was.
    pub(crate) fn lost(&self) {
        if let Some(pass) = &self.pass {
            pass.lost();
        }
    }
}

impl Deref for Link {
    type Target = TcpStream;

    fn deref(&self) -> &TcpStream {
        &self.stream
    }
}

/// The `Authorization` that opencode's own programs give for `password`.
pub(crate) fn basic(password: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("opencode:{password}")))
}

/// `text` as a value in a query.
pub(crate) fn encoded(text: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~/".contains(&byte) {
            out.push(char::from(byte));
        } else {
            // Writing to a String never fails.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

impl Api {
    pub(crate) fn new(at: SocketAddr, password: &str) -> Self {
        Self {
            way: Way::At(at),
            authorization: Some(basic(password)),
            by: None,
            limits: LIMITS,
        }
    }

    /// Of a server that asks for no password at `at`, as one behind a launcher's command.
    pub(crate) fn open_at(at: SocketAddr) -> Self {
        Self {
            way: Way::At(at),
            authorization: None,
            by: None,
            limits: LIMITS,
        }
    }

    /// As [`Self::open_at`], for as many questions as are answered `by` then, each in few words.
    pub(crate) fn open_until(at: SocketAddr, by: Instant) -> Self {
        Self {
            by: Some(by),
            limits: LITTLE,
            ..Self::open_at(at)
        }
    }

    /// Of the server behind `gate`, which asks for no password either.
    pub(crate) fn behind(gate: Arc<Gate>) -> Self {
        Self {
            way: Way::Gate(gate),
            authorization: None,
            by: None,
            limits: LIMITS,
        }
    }

    pub(crate) fn get(&self, path: &str) -> Result<Value, ApiError> {
        self.ask("GET", path, &[])
    }

    pub(crate) fn post(&self, path: &str, body: &Value) -> Result<Value, ApiError> {
        self.ask("POST", path, body.to_string().as_bytes())
    }

    pub(crate) fn put(&self, path: &str, body: &Value) -> Result<Value, ApiError> {
        self.ask("PUT", path, body.to_string().as_bytes())
    }

    pub(crate) fn patch(&self, path: &str, body: &Value) -> Result<Value, ApiError> {
        self.ask("PATCH", path, body.to_string().as_bytes())
    }

    pub(crate) fn delete(&self, path: &str) -> Result<Value, ApiError> {
        self.ask("DELETE", path, &[])
    }

    fn ask(&self, method: &str, path: &str, body: &[u8]) -> Result<Value, ApiError> {
        let response = self.exchange(method, path, body).map_err(ApiError::Io)?;
        answer_within(path, &response, self.limits)
    }

    /// Opens the stream at `path`, read as far as its head: what comes after is events.
    pub(crate) fn stream(&self, path: &str) -> Result<Link, ApiError> {
        let stream = self.send("GET", path, &[]).map_err(ApiError::Io)?;
        stream
            .set_read_timeout(Some(ANSWERED))
            .map_err(ApiError::Io)?;
        let mut head = Vec::new();
        let mut byte = [0];
        while !head.ends_with(b"\r\n\r\n") && head.len() < LIMITS.head {
            (&*stream).read_exact(&mut byte).map_err(ApiError::Io)?;
            head.extend_from_slice(&byte);
        }
        if head.starts_with(b"HTTP/1.1 200 ") {
            // Nothing may happen for hours.
            stream.set_read_timeout(None).map_err(ApiError::Io)?;
            return Ok(stream);
        }
        let status = head.split(|byte| *byte == b' ').nth(1);
        let status = status.and_then(|status| std::str::from_utf8(status).ok()?.parse().ok());
        Err(match status {
            Some(status) => ApiError::Status {
                path: path.to_owned(),
                status,
                why: "it gave no events".to_owned(),
            },
            None => ApiError::Failed(format!("opencode gave no events at {path}")),
        })
    }

    pub(crate) fn link(&self) -> io::Result<Link> {
        match &self.way {
            Way::At(at) => Ok(Link {
                stream: connected_within(at, left(self.answered_by())?)?,
                at: *at,
                pass: None,
            }),
            Way::Gate(gate) => gate.link(),
        }
    }

    fn send(&self, method: &str, path: &str, body: &[u8]) -> io::Result<Link> {
        let link = self.link()?;
        let login = match &self.authorization {
            Some(authorization) => format!("Authorization: {authorization}\r\n"),
            None => String::new(),
        };
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\n{login}\
             Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            link.at,
            body.len()
        );
        (&*link).write_all(head.as_bytes())?;
        (&*link).write_all(body)?;
        Ok(link)
    }

    fn exchange(&self, method: &str, path: &str, body: &[u8]) -> io::Result<Vec<u8>> {
        let by = self.answered_by();
        response(&*self.send(method, path, body)?, by, self.limits)
    }

    /// When what is asked now has to be answered.
    fn answered_by(&self) -> Instant {
        let by = Instant::now() + ANSWERED;
        self.by.map_or(by, |all| all.min(by))
    }
}

/// A connection to `at` that no write holds up for ever.
pub(crate) fn connected(at: &SocketAddr) -> io::Result<TcpStream> {
    connected_within(at, ANSWERED)
}

fn connected_within(at: &SocketAddr, time: Duration) -> io::Result<TcpStream> {
    let stream = TcpStream::connect_timeout(at, time)?;
    stream.set_write_timeout(Some(time))?;
    Ok(stream)
}

/// The time there is `by` then, which is never none.
fn left(by: Instant) -> io::Result<Duration> {
    let left = by.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(left)
}

/// Whether what answers on `link` has `session`. `link` takes no request after it: what leads there
/// may close it. An error where it doesn't say.
pub(crate) fn has_session(link: &Link, session: &str) -> Result<bool, ApiError> {
    let path = format!("/api/session/{session}");
    let head = format!(
        "GET {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        link.at
    );
    let mut stream: &TcpStream = link;
    let response = stream
        .write_all(head.as_bytes())
        .and_then(|()| response(stream, Instant::now() + ANSWERED, LIMITS));
    is_there(session, answer(&path, &response.map_err(ApiError::Io)?))
}

/// Whether a server that `said` this, asked for `session`, has it. An error where it doesn't say.
pub(crate) fn is_there(session: &str, said: Result<Value, ApiError>) -> Result<bool, ApiError> {
    match said {
        Ok(said) => Ok(said.pointer("/data/id").and_then(Value::as_str) == Some(session)),
        Err(ApiError::Status { status: 404, .. }) => Ok(false),
        Err(error) => Err(error),
    }
}

/// One whole response from `stream`, which has come `by` then.
fn response(mut stream: &TcpStream, by: Instant, limits: Limits) -> io::Result<Vec<u8>> {
    let mut framing = Framing::new(limits);
    let mut response = Vec::new();
    let mut chunk = vec![0; 64 << 10];
    loop {
        if let Some(end) = framing.end_of(&response) {
            response.truncate(end);
            return Ok(response);
        }
        stream.set_read_timeout(Some(left(by)?))?;
        match stream.read(&mut chunk) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => response.extend_from_slice(chunk.get(..n).unwrap_or_default()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// What a whole response to a request for `path` holds: its JSON, or null when it has no body.
///
/// # Errors
///
/// [`ApiError::Status`] when its status isn't a success, and [`ApiError::Failed`] when it isn't a
/// response, or its body isn't JSON.
pub fn answer(path: &str, response: &[u8]) -> Result<Value, ApiError> {
    answer_within(path, response, LIMITS)
}

fn answer_within(path: &str, response: &[u8], limits: Limits) -> Result<Value, ApiError> {
    let unread = || ApiError::Failed(format!("opencode's answer to {path} can't be read"));
    let (head, _) = framing::split_head(response).ok_or_else(unread)?;
    let status: u16 = head
        .strip_prefix("HTTP/1.1 ")
        .and_then(|rest| rest.get(..3))
        .and_then(|digits| digits.parse().ok())
        .ok_or_else(unread)?;
    if framing::content_length(head).is_some_and(|length| length > limits.body) {
        // None of it was read, which isn't an empty one.
        return Err(unread());
    }
    let body = framing::body(response, limits).ok_or_else(unread)?;
    if !(200..300).contains(&status) {
        let text = String::from_utf8_lossy(&body);
        let start: String = text.chars().take(WHY_MAX).collect();
        return Err(ApiError::Status {
            path: path.to_owned(),
            status,
            // It goes into logs too, and may be another computer's.
            why: one_line(&start, WHY_MAX),
        });
    }
    if body.is_empty() {
        return Ok(Value::Null);
    }
    bazhen_json::from_slice(&body).map_err(|_| unread())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn response(status: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    #[test]
    fn reads_a_successs_json_in_one_piece_or_in_chunks_and_an_empty_one_as_null() {
        let whole = answer("/x", &response("200 OK", r#"{"a":1}"#)).unwrap();
        assert_eq!(whole, json!({ "a": 1 }));
        let chunks = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n{\"a\r\n4\r\n\":1}\r\n0\r\n\r\n";
        assert_eq!(answer("/x", chunks).unwrap(), json!({ "a": 1 }));
        assert_eq!(
            answer("/x", &response("204 No Content", "")).unwrap(),
            Value::Null
        );
    }

    #[test]
    fn tells_a_refusal_by_its_status_and_the_start_of_its_words() {
        let told = answer("/x", &response("404 Not Found", &"w".repeat(WHY_MAX + 1))).unwrap_err();
        let expected = format!("opencode answered 404 to /x: {}", "w".repeat(WHY_MAX));
        assert_eq!(told.to_string(), expected);
    }

    #[test]
    fn tells_a_refusal_in_one_line() {
        let told = answer("/x", &response("500 No", "a\r\nb\u{1b}[2Jc\u{2028}d")).unwrap_err();
        assert_eq!(told.to_string(), "opencode answered 500 to /x: a b [2Jc d");
    }

    #[test]
    fn refuses_what_is_no_response_and_a_body_that_is_not_json() {
        for bytes in [
            b"".to_vec(),
            b"HTTP/1.1 200 OK".to_vec(),
            b"hello\r\n\r\n{}".to_vec(),
            response("200 OK", "<html>"),
        ] {
            let told = answer("/x", &bytes).unwrap_err().to_string();
            assert_eq!(told, "opencode's answer to /x can't be read");
        }
    }
}
