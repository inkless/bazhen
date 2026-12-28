//! `/v1/computers/line` as another computer's Bazhen opens it: one socket, a line in each frame.

use bazhen_protocol::away::MailLine;
use tungstenite::client::IntoClientRequest as _;
use tungstenite::{Message, WebSocket};

use super::Res;
use super::http::{Conn, Via};

/// Where the line is.
pub(crate) const LINE: &str = "/v1/computers/line";

/// An open line, read as the daemon speaks, each line within the connection's bound.
#[derive(Debug)]
pub(crate) struct LineSocket(WebSocket<Conn>);

impl LineSocket {
    /// Opens the line over `via`.
    pub(crate) fn open(via: &Via) -> Res<Self> {
        let request = format!("ws://localhost{LINE}").into_client_request()?;
        let (socket, _) = tungstenite::client(request, via.connect()?)
            .map_err(|e| format!("opening {LINE}: {e}"))?;
        Ok(Self(socket))
    }

    pub(crate) fn say(&mut self, line: &MailLine) -> Res<()> {
        self.0.send(Message::text(serde_json::to_string(line)?))?;
        Ok(())
    }

    /// The next line the daemon says.
    pub(crate) fn heard(&mut self) -> Res<MailLine> {
        loop {
            match self.0.read()? {
                Message::Text(text) => {
                    return MailLine::read(text.as_bytes())
                        .map_err(|unread| format!("{unread:?}: {text}").into());
                }
                Message::Close(close) => return Err(format!("closed: {close:?}").into()),
                _ => {}
            }
        }
    }
}
