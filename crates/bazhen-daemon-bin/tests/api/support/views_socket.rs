//! `/v1/views` as an app opens it: one socket, its frames read in the order they came.

use bazhen_protocol::views::ViewServerFrame;
use serde_json::Value;
use tungstenite::client::IntoClientRequest as _;
use tungstenite::http::HeaderValue;
use tungstenite::{Message, WebSocket};

use super::Res;
use super::http::{Conn, Via};

/// An open views socket, read as frames come, each within the connection's bound.
#[derive(Debug)]
pub(crate) struct ViewSocket(WebSocket<Conn>);

impl ViewSocket {
    /// Opens `/v1/views` over `via`.
    pub(crate) fn open(via: &Via) -> Res<Self> {
        let mut request = "ws://localhost/v1/views".into_client_request()?;
        request
            .headers_mut()
            .insert("host", HeaderValue::from_str(&via.host())?);
        let (socket, _) = tungstenite::client(request, via.connect()?)
            .map_err(|e| format!("opening /v1/views: {e}"))?;
        Ok(Self(socket))
    }

    pub(crate) fn send(&mut self, frame: &Value) -> Res<()> {
        self.0.send(Message::text(frame.to_string()))?;
        Ok(())
    }

    /// The next frame the daemon sends.
    pub(crate) fn next(&mut self) -> Res<ViewServerFrame> {
        loop {
            match self.0.read()? {
                Message::Text(text) => {
                    return serde_json::from_str(&text).map_err(|e| format!("{e}: {text}").into());
                }
                Message::Close(close) => return Err(format!("closed: {close:?}").into()),
                _ => {}
            }
        }
    }
}
