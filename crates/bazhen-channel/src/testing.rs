//! The server's side of a channel, as this crate's tests and those of the crates above stand in for
//! a harness's own server. Compiled only in tests: under the `testing` feature, which a shipped
//! build never turns on.

#[cfg(test)]
mod own;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::Value;
use tokio::net::{UnixListener, UnixStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

#[cfg(test)]
pub(crate) use own::*;

/// Why the server's side couldn't go on.
pub type Failed = Box<dyn std::error::Error + Send + Sync>;

/// A server's side of one connection: a WebSocket it accepted.
pub type Server = WebSocketStream<UnixStream>;

/// The next connection to `listener`.
///
/// # Errors
///
/// When none can be accepted, or it doesn't open a WebSocket.
pub async fn try_accepted(listener: &UnixListener) -> Result<Server, Failed> {
    let (stream, _) = listener.accept().await?;
    Ok(tokio_tungstenite::accept_async(stream).await?)
}

/// The next message the client sent.
///
/// # Errors
///
/// When the connection ends first, or the message isn't JSON.
pub async fn try_heard(server: &mut Server) -> Result<Value, Failed> {
    loop {
        let next = server.next().await.ok_or("the client hung up")??;
        if let Message::Text(text) = next {
            return Ok(serde_json::from_str(text.as_str())?);
        }
    }
}

/// Sends `value` to the client.
///
/// # Errors
///
/// When the connection has ended.
pub async fn try_say(server: &mut Server, value: &Value) -> Result<(), Failed> {
    Ok(server.send(Message::text(value.to_string())).await?)
}
