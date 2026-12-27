//! Requests to an agent's own opencode server, over loopback TCP.

use std::fmt;
use std::io::{self, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bazhen_client::Limits;
use bazhen_client::framing::{self, Framing};
use serde_json::Value;

/// Longer than the server takes to answer what is asked of it here.
const ANSWERED: Duration = Duration::from_secs(30);

const LIMITS: Limits = Limits {
    head: 64 << 10,
    body: 16 << 20,
    chunked: true,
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

pub(crate) struct Api {
    at: SocketAddr,
    authorization: String,
}

impl Api {
    pub(crate) fn new(at: SocketAddr, password: &str) -> Self {
        Self {
            at,
            authorization: format!("Basic {}", STANDARD.encode(format!("opencode:{password}"))),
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

    fn ask(&self, method: &str, path: &str, body: &[u8]) -> Result<Value, ApiError> {
        let response = self.exchange(method, path, body).map_err(ApiError::Io)?;
        answer(path, &response)
    }

    /// Opens the stream at `path`, read as far as its head: what comes after is events.
    pub(crate) fn stream(&self, path: &str) -> Result<TcpStream, ApiError> {
        let mut stream = self.send("GET", path, &[]).map_err(ApiError::Io)?;
        stream
            .set_read_timeout(Some(ANSWERED))
            .map_err(ApiError::Io)?;
        let mut head = Vec::new();
        let mut byte = [0];
        while !head.ends_with(b"\r\n\r\n") && head.len() < LIMITS.head {
            stream.read_exact(&mut byte).map_err(ApiError::Io)?;
            head.extend_from_slice(&byte);
        }
        if head.starts_with(b"HTTP/1.1 200 ") {
            // Nothing may happen for hours.
            stream.set_read_timeout(None).map_err(ApiError::Io)?;
            return Ok(stream);
        }
        Err(ApiError::Failed(format!(
            "opencode gave no events at {path}"
        )))
    }

    fn send(&self, method: &str, path: &str, body: &[u8]) -> io::Result<TcpStream> {
        let mut stream = TcpStream::connect_timeout(&self.at, ANSWERED)?;
        stream.set_write_timeout(Some(ANSWERED))?;
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.at,
            self.authorization,
            body.len()
        );
        stream.write_all(head.as_bytes())?;
        stream.write_all(body)?;
        Ok(stream)
    }

    fn exchange(&self, method: &str, path: &str, body: &[u8]) -> io::Result<Vec<u8>> {
        let by = Instant::now() + ANSWERED;
        let mut stream = self.send(method, path, body)?;
        let mut framing = Framing::new(LIMITS);
        let mut response = Vec::new();
        let mut chunk = vec![0; 64 << 10];
        loop {
            if let Some(end) = framing.end_of(&response) {
                response.truncate(end);
                return Ok(response);
            }
            let left = by.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            stream.set_read_timeout(Some(left))?;
            match stream.read(&mut chunk) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => response.extend_from_slice(chunk.get(..n).unwrap_or_default()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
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
    let unread = || ApiError::Failed(format!("opencode's answer to {path} can't be read"));
    let (head, _) = framing::split_head(response).ok_or_else(unread)?;
    let status: u16 = head
        .strip_prefix("HTTP/1.1 ")
        .and_then(|rest| rest.get(..3))
        .and_then(|digits| digits.parse().ok())
        .ok_or_else(unread)?;
    let body = framing::body(response, LIMITS).ok_or_else(unread)?;
    if !(200..300).contains(&status) {
        let text = String::from_utf8_lossy(&body);
        return Err(ApiError::Status {
            path: path.to_owned(),
            status,
            why: text.chars().take(WHY_MAX).collect(),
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
