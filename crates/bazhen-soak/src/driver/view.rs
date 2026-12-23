//! A view of a terminal, as `bazhen terminals attach` opens one over the daemon's socket: the
//! snapshot it opened on, the output after it, and what it types.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use bazhen_holder_engine::Size;
use bazhen_protocol::id::protocol_id;
use bazhen_protocol::stream::{AttachmentMode, StreamClientFrame, StreamServerFrame};
use futures_util::{SinkExt as _, StreamExt as _};
use tokio::net::UnixStream;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;

/// How long a view may take to open, or to have what it waits for.
const WITHIN: Duration = Duration::from_secs(10);

/// What a view has had, as the daemon sent it.
#[derive(Debug, Default)]
struct Seen {
    /// Every byte of output, in order.
    raw: Vec<u8>,
    /// Where the snapshot it opened on ends in `raw`, once it has arrived whole.
    snapshot_end: Option<usize>,
    attached: bool,
    /// The latest lease: whether this view drives, and under which epoch.
    lease: Option<(bool, u64)>,
    /// Chunks of output past the snapshot holding an `x`: only an echo prints one.
    echoes: u64,
    /// Why the view ended, once it has.
    ended: Option<String>,
}

fn lock(seen: &Mutex<Seen>) -> MutexGuard<'_, Seen> {
    seen.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One open view, read and written by tasks of its own until it closes or drops.
#[derive(Debug)]
pub(crate) struct View {
    seen: Arc<Mutex<Seen>>,
    /// Bumped each time `seen` changes.
    changed: watch::Receiver<u64>,
    send: mpsc::UnboundedSender<Message>,
    tasks: JoinSet<()>,
}

fn text(frame: &StreamClientFrame) -> Message {
    // A frame of the protocol's own types always serializes.
    Message::text(serde_json::to_string(frame).unwrap_or_default())
}

impl View {
    /// Opens a view of `terminal` on the daemon at `socket`, sized `size`.
    pub(crate) async fn open(
        socket: &Path,
        terminal: &str,
        mode: AttachmentMode,
        size: Size,
    ) -> Result<Self, String> {
        let opening = async {
            let stream = UnixStream::connect(socket)
                .await
                .map_err(|e| format!("connecting to {}: {e}", socket.display()))?;
            let request = format!("ws://localhost/v1/terminals/{terminal}/stream")
                .into_client_request()
                .map_err(|e| e.to_string())?;
            let (ws, _) = tokio_tungstenite::client_async(request, stream)
                .await
                .map_err(|e| format!("attaching to {terminal}: {e}"))?;
            Ok::<_, String>(ws)
        };
        let ws = tokio::time::timeout(WITHIN, opening)
            .await
            .map_err(|_| format!("attaching to {terminal} took over {WITHIN:?}"))??;
        let (mut sink, mut stream) = ws.split();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let (bump, changed) = watch::channel(0_u64);
        let (send, mut sending) = mpsc::unbounded_channel::<Message>();
        let mut tasks = JoinSet::new();
        tasks.spawn(async move {
            while let Some(message) = sending.recv().await {
                let closing = matches!(message, Message::Close(_));
                if sink.send(message).await.is_err() || closing {
                    return;
                }
            }
        });
        let reading = Arc::clone(&seen);
        let answer = send.clone();
        tasks.spawn(async move {
            while let Some(message) = stream.next().await {
                let Ok(message) = message else {
                    break;
                };
                let epoch = read(&reading, message);
                // As a browser does: what it types counts only under the epoch it last heard of.
                if let Some(epoch) = epoch {
                    let _ = answer.send(text(&StreamClientFrame::Epoch { epoch }));
                }
                bump.send_modify(|n| *n += 1);
            }
            lock(&reading)
                .ended
                .get_or_insert_with(|| "closed".to_owned());
            bump.send_modify(|n| *n += 1);
        });
        let hello = StreamClientFrame::Hello {
            protocol_id: Some(protocol_id().to_owned()),
            mode,
            cols: size.cols,
            rows: size.rows,
            resumes: None,
        };
        send.send(text(&hello))
            .map_err(|_| "the view closed as it opened".to_owned())?;
        Ok(Self {
            seen,
            changed,
            send,
            tasks,
        })
    }

    /// Waits until `ready` holds of what the view has seen, within `WITHIN`.
    async fn until(&mut self, what: &str, ready: impl Fn(&Seen) -> bool) -> Result<(), String> {
        let waiting = async {
            loop {
                {
                    let seen = lock(&self.seen);
                    if ready(&seen) {
                        return Ok(());
                    }
                    if let Some(why) = &seen.ended {
                        return Err(format!("the view {why} before {what}"));
                    }
                }
                if self.changed.changed().await.is_err() {
                    return Err(format!("the view closed before {what}"));
                }
            }
        };
        tokio::time::timeout(WITHIN, waiting)
            .await
            .map_err(|_| format!("timed out waiting for {what}"))?
    }

    /// Waits for the snapshot the view opened on, and says when it had arrived.
    pub(crate) async fn snapshotted(&mut self) -> Result<SystemTime, String> {
        self.until("a view's snapshot", |seen| seen.snapshot_end.is_some())
            .await?;
        Ok(SystemTime::now())
    }

    /// Waits until `ready` holds of every byte of output the view has had, within `WITHIN`.
    pub(crate) async fn shows(
        &mut self,
        what: &str,
        ready: impl Fn(&[u8]) -> bool,
    ) -> Result<(), String> {
        self.until(what, |seen| ready(&seen.raw)).await
    }

    /// Engages the view, as a click would, and waits until it drives the terminal.
    pub(crate) async fn drive(&mut self) -> Result<(), String> {
        self.until("the attachment", |seen| seen.attached).await?;
        self.send(text(&StreamClientFrame::Engage))?;
        self.until("the lease", |seen| matches!(seen.lease, Some((true, _))))
            .await
    }

    fn send(&self, message: Message) -> Result<(), String> {
        self.send
            .send(message)
            .map_err(|_| "the view has closed".to_owned())
    }

    /// Types `bytes` into the terminal.
    pub(crate) fn type_bytes(&self, bytes: &[u8]) -> Result<(), String> {
        self.send(Message::binary(bytes.to_vec()))
    }

    /// The snapshot the view opened on, and the output after it.
    pub(crate) fn taken(&self) -> (Vec<u8>, Vec<u8>) {
        let seen = lock(&self.seen);
        let end = seen.snapshot_end.unwrap_or(0);
        let (snapshot, stream) = seen.raw.split_at(end.min(seen.raw.len()));
        (snapshot.to_vec(), stream.to_vec())
    }

    /// Every byte of output the view has had.
    pub(crate) fn received(&self) -> Vec<u8> {
        lock(&self.seen).raw.clone()
    }

    /// How many echoes the view has had.
    pub(crate) fn echoes(&self) -> u64 {
        lock(&self.seen).echoes
    }

    /// Waits for an echo past the `before`th, until `within`: whether one came.
    pub(crate) async fn echoed(&mut self, before: u64, within: Duration) -> bool {
        let waiting = self.until("an echo", |seen| seen.echoes > before);
        matches!(tokio::time::timeout(within, waiting).await, Ok(Ok(())))
    }

    /// Closes the view, and waits a moment for the daemon to take the close.
    pub(crate) async fn close(mut self) {
        let _ = self.send(Message::Close(None));
        let tasks = &mut self.tasks;
        let _ = tokio::time::timeout(Duration::from_secs(1), async {
            while tasks.join_next().await.is_some() {}
        })
        .await;
    }
}

/// Takes in one message: the epoch to answer under, if it brings a new lease or the attachment.
fn read(seen: &Mutex<Seen>, message: Message) -> Option<u64> {
    let mut seen = lock(seen);
    match message {
        Message::Binary(bytes) => {
            if seen.snapshot_end.is_some() && bytes.contains(&b'x') {
                seen.echoes += 1;
            }
            seen.raw.extend_from_slice(&bytes);
            None
        }
        Message::Text(text) => {
            let frame = serde_json::from_str::<StreamServerFrame>(text.as_str()).ok()?;
            match frame {
                StreamServerFrame::SnapshotEnd => {
                    seen.snapshot_end = Some(seen.raw.len());
                    None
                }
                StreamServerFrame::Attached { .. } => {
                    seen.attached = true;
                    seen.lease.map(|(_, epoch)| epoch)
                }
                StreamServerFrame::Lease { driver, epoch, .. } => {
                    seen.lease = Some((driver, epoch));
                    seen.attached.then_some(epoch)
                }
                StreamServerFrame::Closed => {
                    seen.ended = Some("closed with its terminal".to_owned());
                    None
                }
                StreamServerFrame::Ended { reason } => {
                    seen.ended = Some(format!("was ended: {reason:?}"));
                    None
                }
                StreamServerFrame::Error { message, .. } => {
                    seen.ended = Some(format!("failed: {message}"));
                    None
                }
                _ => None,
            }
        }
        _ => None,
    }
}
