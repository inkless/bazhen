//! A view of a terminal: the stream a browser, or `bazhen terminals attach`, opens on it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bazhen_protocol::id::protocol_id;
use bazhen_protocol::stream::{AttachmentMode, StreamClientFrame, StreamServerFrame};
use tungstenite::client::IntoClientRequest as _;
use tungstenite::handshake::HandshakeError;
use tungstenite::http::HeaderValue;
use tungstenite::{Message, WebSocket};

use super::events::Refused;
use super::http::{Conn, Via};
use super::{Res, SETTLE};

/// How long the reader waits for a frame before it sends what the test has queued.
const TURN: Duration = Duration::from_millis(20);

/// The most of a view's output kept to read: past it, a flood is only counted.
const KEPT: usize = 16 * 1024 * 1024;

/// A view's size, in cells.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Size {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

impl Default for Size {
    fn default() -> Self {
        Self {
            cols: 100,
            rows: 30,
        }
    }
}

/// How a view is opened: the page it is from, the host it names and the `Authorization` header it
/// shows, if any, and its size.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Opening<'a> {
    pub(crate) origin: Option<&'a str>,
    pub(crate) host: Option<&'a str>,
    pub(crate) pass: Option<&'a str>,
    pub(crate) size: Size,
}

/// Everything the daemon has sent a view.
#[derive(Debug, Default, Clone)]
pub(crate) struct Seen {
    pub(crate) frames: Vec<StreamServerFrame>,
    /// The terminal's output, snapshot included, as it came, up to `KEPT` bytes of it.
    pub(crate) output: Vec<u8>,
    /// How many bytes of output the view has had, kept or not.
    pub(crate) received: usize,
    /// Where the snapshot the view opened on ends in `output`, once it has.
    pub(crate) snapshot_end: Option<usize>,
    /// Each size the view was told the terminal has, and how much of `output` came before it.
    pub(crate) resizes: Vec<(usize, Size)>,
    /// Whether the daemon has closed the view.
    pub(crate) ended: bool,
    /// A text frame that wasn't a frame of the protocol.
    unread: Option<String>,
    /// Why reading the view stopped, if not by the daemon closing it.
    failed: Option<String>,
}

impl Seen {
    pub(crate) fn attached(&self) -> bool {
        self.frames
            .iter()
            .any(|f| matches!(f, StreamServerFrame::Attached { .. }))
    }

    /// Whether the view drives the terminal, by the latest lease it was told of.
    pub(crate) fn driving(&self) -> bool {
        self.lease().is_some_and(|(driver, _)| driver)
    }

    fn lease(&self) -> Option<(bool, u64)> {
        self.frames.iter().rev().find_map(|f| match f {
            StreamServerFrame::Lease { driver, epoch, .. } => Some((*driver, *epoch)),
            _ => None,
        })
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.output).into_owned()
    }

    pub(crate) fn snapshot(&self) -> Option<&[u8]> {
        self.output.get(..self.snapshot_end?)
    }
}

type Shared = Arc<(Mutex<Seen>, Condvar)>;

/// What a test asks of the view's socket, which only its reader touches.
enum Out {
    Send(Message, Sender<Result<(), String>>),
    Close,
    /// Closes the view and drops its connection at once, as a closed tab does.
    Stop,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One open view, read on a thread of its own, which a test types into and reads. The thread owns
/// the socket, and sends what the test queues between reads, so a flood of output can't keep a
/// write out.
#[derive(Debug)]
pub(crate) struct View {
    out: Sender<Out>,
    seen: Shared,
    stalled: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
}

impl View {
    /// Opens a view of `terminal` over `via` in `mode`: the view, once it has said hello, or the
    /// status its upgrade was refused with.
    pub(crate) fn open(
        via: &Via,
        terminal: &str,
        mode: AttachmentMode,
        opening: Opening<'_>,
    ) -> Res<Result<Self, Refused>> {
        let path = format!("/v1/terminals/{terminal}/stream");
        let mut request = format!("ws://localhost{path}").into_client_request()?;
        let headers = request.headers_mut();
        let host = opening.host.map_or_else(|| via.host(), str::to_owned);
        headers.insert("host", HeaderValue::from_str(&host)?);
        for (name, value) in [("origin", opening.origin), ("authorization", opening.pass)] {
            if let Some(value) = value {
                headers.insert(name, HeaderValue::from_str(value)?);
            }
        }
        let mut socket = match tungstenite::client(request, via.connect()?) {
            Ok((socket, _)) => socket,
            Err(HandshakeError::Failure(tungstenite::Error::Http(response))) => {
                return Ok(Err(Refused(response.status().as_u16())));
            }
            Err(e) => return Err(format!("upgrading {path}: {e}").into()),
        };
        socket.get_ref().reads_within(TURN)?;
        // The writes stay bounded: one the daemon stops reading fails the test.
        let hello = StreamClientFrame::Hello {
            protocol_id: Some(protocol_id().to_owned()),
            mode,
            cols: opening.size.cols,
            rows: opening.size.rows,
            resumes: None,
        };
        socket.send(Message::text(serde_json::to_string(&hello)?))?;
        let (out, queued) = mpsc::channel();
        let seen = Shared::default();
        let stalled = Arc::new(AtomicBool::new(false));
        let reader = thread::spawn({
            let (seen, stalled) = (Arc::clone(&seen), Arc::clone(&stalled));
            move || read(socket, &queued, &seen, &stalled)
        });
        Ok(Ok(Self {
            out,
            seen,
            stalled,
            reader: Some(reader),
        }))
    }

    /// Everything the view has had so far.
    pub(crate) fn seen(&self) -> Res<Seen> {
        let seen = lock(&self.seen.0);
        match &seen.unread {
            Some(unread) => Err(format!("a frame not of the protocol: {unread}").into()),
            None => Ok(seen.clone()),
        }
    }

    /// The sizes the view was told its terminal has, in order, as columns and rows.
    pub(crate) fn told_sizes(&self) -> Res<Vec<(u16, u16)>> {
        let resizes = self.seen()?.resizes;
        Ok(resizes
            .iter()
            .map(|(_, size)| (size.cols, size.rows))
            .collect())
    }

    /// Waits until what the view has had satisfies `done`, failing with `what` past the bound.
    pub(crate) fn wait_for(&self, what: &str, done: impl Fn(&Seen) -> bool) -> Res<Seen> {
        let (seen, changed) = &*self.seen;
        let started = Instant::now();
        let mut guard = lock(seen);
        // Its output may be a flood: it is copied only once it is what was waited for.
        loop {
            if let Some(unread) = &guard.unread {
                return Err(format!("a frame not of the protocol: {unread}").into());
            }
            if done(&guard) {
                return Ok(guard.clone());
            }
            let left = SETTLE.saturating_sub(started.elapsed());
            if left.is_zero() || guard.ended {
                let tail = guard.output.len().saturating_sub(4096);
                let why = match (&guard.failed, guard.ended) {
                    (Some(failed), _) => format!("the view failed ({failed}) before {what}"),
                    (None, true) => format!("the view ended before {what}"),
                    (None, false) => format!("waited {SETTLE:?} for {what}"),
                };
                return Err(format!(
                    "{why}; the view had {:?} and, last, {:?}",
                    guard.frames,
                    String::from_utf8_lossy(guard.output.get(tail..).unwrap_or_default())
                )
                .into());
            }
            guard = changed
                .wait_timeout(guard, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// How many bytes of output the view has had, without copying them.
    pub(crate) fn received(&self) -> usize {
        lock(&self.seen.0).received
    }

    /// Whether the daemon has closed the view.
    pub(crate) fn has_ended(&self) -> bool {
        lock(&self.seen.0).ended
    }

    pub(crate) fn attached(&self) -> Res<Seen> {
        self.wait_for("the attachment", Seen::attached)
    }

    /// The id of the view's attachment, once it is attached.
    pub(crate) fn attachment_id(&self) -> Res<String> {
        self.attached()?
            .frames
            .iter()
            .find_map(|f| match f {
                StreamServerFrame::Attached { attachment_id, .. } => {
                    Some(attachment_id.to_string())
                }
                _ => None,
            })
            .ok_or_else(|| "no attachment".into())
    }

    /// Engages the view, as a click would, and waits until it drives the terminal.
    pub(crate) fn drive(&self) -> Res<()> {
        self.attached()?;
        self.send(&StreamClientFrame::Engage)?;
        self.wait_for("the lease", Seen::driving)?;
        Ok(())
    }

    pub(crate) fn send(&self, frame: &StreamClientFrame) -> Res<()> {
        self.write(Message::text(serde_json::to_string(frame)?))
    }

    /// Types `text` into the terminal, as a browser's keys are sent.
    pub(crate) fn type_text(&self, text: &str) -> Res<()> {
        self.write(Message::binary(text.as_bytes().to_vec()))
    }

    /// Has the reader send `message`, once it is between reads, and waits until it has.
    fn write(&self, message: Message) -> Res<()> {
        let (sent, result) = mpsc::channel();
        self.out
            .send(Out::Send(message, sent))
            .map_err(|_| "the view has ended")?;
        result.recv().map_err(|_| "the view has ended")??;
        Ok(())
    }

    /// Stops reading the view, as a stalled browser does: the daemon's sends back up.
    pub(crate) fn stall(&self) {
        self.stalled.store(true, Ordering::Relaxed);
    }

    pub(crate) fn resume(&self) {
        self.stalled.store(false, Ordering::Relaxed);
    }

    /// Waits until the daemon has closed the view.
    pub(crate) fn ended(&self) -> Res<Seen> {
        self.wait_for("the view to end", |seen| seen.ended)
    }

    /// Closes the view from this end; the daemon's answer ends it.
    pub(crate) fn close(&self) {
        let _ = self.out.send(Out::Close);
    }
}

/// Reads the view's frames into `seen` until the daemon closes it, answering a lease or an
/// attachment with the lease epoch, as a browser does: what it types counts only under the epoch
/// it last heard of. Between reads, it sends what the test has queued.
fn read(
    mut socket: WebSocket<Conn>,
    queued: &Receiver<Out>,
    shared: &Shared,
    stalled: &AtomicBool,
) {
    let (seen, changed) = &**shared;
    'reading: loop {
        while let Ok(out) = queued.try_recv() {
            match out {
                Out::Send(message, sent) => {
                    let _ = sent.send(socket.send(message).map_err(|e| e.to_string()));
                }
                Out::Close => {
                    let _ = socket.close(None);
                }
                Out::Stop => {
                    let _ = socket.close(None);
                    socket.get_ref().shutdown();
                    break 'reading;
                }
            }
        }
        if stalled.load(Ordering::Relaxed) {
            thread::sleep(TURN);
            continue;
        }
        let message = match socket.read() {
            Ok(message) => message,
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => break,
            Err(e) => {
                lock(seen).failed = Some(e.to_string());
                break;
            }
        };
        let mut answer = None;
        {
            let mut seen = lock(seen);
            match message {
                Message::Binary(bytes) => {
                    seen.received += bytes.len();
                    let room = KEPT.saturating_sub(seen.output.len());
                    seen.output
                        .extend_from_slice(bytes.get(..room.min(bytes.len())).unwrap_or_default());
                }
                Message::Text(text) => match serde_json::from_str::<StreamServerFrame>(&text) {
                    Ok(frame) => {
                        let answers = matches!(
                            frame,
                            StreamServerFrame::Lease { .. } | StreamServerFrame::Attached { .. }
                        );
                        if matches!(frame, StreamServerFrame::SnapshotEnd) {
                            seen.snapshot_end = Some(seen.output.len());
                        }
                        if let StreamServerFrame::Geometry { cols, rows } = frame {
                            let at = seen.output.len();
                            seen.resizes.push((at, Size { cols, rows }));
                        }
                        seen.frames.push(frame);
                        if let (true, true, Some((_, epoch))) =
                            (answers, seen.attached(), seen.lease())
                        {
                            answer = Some(StreamClientFrame::Epoch { epoch });
                        }
                    }
                    Err(e) => seen.unread = Some(format!("{e}: {text}")),
                },
                Message::Close(_) => break,
                _ => {}
            }
            changed.notify_all();
        }
        if let Some(Ok(text)) = answer.map(|epoch| serde_json::to_string(&epoch)) {
            let _ = socket.send(Message::text(text));
        }
    }
    lock(seen).ended = true;
    changed.notify_all();
}

impl Drop for View {
    fn drop(&mut self) {
        let _ = self.out.send(Out::Stop);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}
