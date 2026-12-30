//! A terminal's stream, `GET /v1/terminals/{id}/stream`, over a WebSocket: a view says hello and
//! joins the terminal's hub, its input goes to the hub as binary frames, and whatever ends it is
//! said in an `error` frame before the close. Each socket is served by a task of the daemon's own,
//! which owns the view's attachment once it has joined and leaves it however the socket ends.

use std::fmt;
use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocketUpgrade, close_code};
use axum::response::Response;
use bazhen_holder_proto::body::Size;
use bazhen_protocol::ids::{AttachmentId, TerminalId};
use bazhen_protocol::stream::{
    AttachmentMode, Resumes, STREAM_FRAME_MAX_BYTES, StreamErrorCode, StreamServerFrame,
};
use bazhen_runtime_holder::HolderRuntime;
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, MissedTickBehavior};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::accept::Held;
use crate::devices::Cut;
use crate::failure::failure_detail;
use crate::heartbeat::{Beat, Heartbeat, Pulse};
use crate::paired;
use crate::routes::{PathId, Shared, not_found};
use crate::shells::Shells;
use crate::stream::closing::{ClosingBudget, MAX_CLOSING_BYTES, Place};
use crate::stream::holder;
use crate::stream::hub::{
    self, Attachment, AttachmentLog, Hub, JoinError, LeaveReason, Runtime, Viewer,
};
use crate::stream::log::StoreLog;
use crate::stream::said::{Said, read};
use crate::stream::view::{self, Inbox, MOST_UNSENT, Outbox, Unsent, ViewSocket, write_one};
use crate::terminals::Answer;
use crate::writer::Writer;

/// The most frames, and bytes of them, read from a view's socket once a send to it has failed, and
/// how long that may take.
const MOST_LAST_FRAMES: usize = 1024;
const MOST_LAST_BYTES: usize = STREAM_FRAME_MAX_BYTES;
const LAST_WITHIN: Duration = Duration::from_secs(1);

/// What a view from another build is told. Where a reload doesn't mend it, the page itself says to
/// start the daemon again.
pub(crate) const ANOTHER_PAGE: &str = "Bazhen was updated. Reload the page.";

/// The hub, as the route drives it.
pub(crate) trait Views: Send + Sync + 'static {
    fn join(
        &self,
        terminal: TerminalId,
        viewer: Viewer,
        size: Size,
        resumes: Option<Resumes>,
    ) -> Answer<'static, Result<Attachment, JoinError>>;

    fn write(&self, terminal: &TerminalId, attachment: &AttachmentId, input: &[u8]);

    fn engage(&self, terminal: &TerminalId, attachment: &AttachmentId);

    fn declare_epoch(&self, terminal: &TerminalId, attachment: &AttachmentId, epoch: u64);

    fn show(&self, terminal: &TerminalId, attachment: &AttachmentId, shown: bool);

    fn resize(&self, terminal: &TerminalId, attachment: &AttachmentId, size: Size);

    fn leave(&self, terminal: &TerminalId, attachment: &AttachmentId, reason: LeaveReason);

    /// Closes every stream, as the daemon stops.
    fn close(&self);
}

impl<R: Runtime, L: AttachmentLog> Views for Hub<R, L> {
    fn join(
        &self,
        terminal: TerminalId,
        viewer: Viewer,
        size: Size,
        resumes: Option<Resumes>,
    ) -> Answer<'static, Result<Attachment, JoinError>> {
        let hub = self.clone();
        Box::pin(async move { hub.join(&terminal, viewer, size, resumes).await })
    }

    fn write(&self, terminal: &TerminalId, attachment: &AttachmentId, input: &[u8]) {
        Hub::write(
            self,
            terminal,
            &hub::Writer::View(attachment.clone()),
            input,
        );
    }

    fn engage(&self, terminal: &TerminalId, attachment: &AttachmentId) {
        Hub::engage(self, terminal, attachment);
    }

    fn declare_epoch(&self, terminal: &TerminalId, attachment: &AttachmentId, epoch: u64) {
        Hub::declare_epoch(self, terminal, attachment, epoch);
    }

    fn show(&self, terminal: &TerminalId, attachment: &AttachmentId, shown: bool) {
        Hub::show(self, terminal, attachment, shown);
    }

    fn resize(&self, terminal: &TerminalId, attachment: &AttachmentId, size: Size) {
        Hub::resize(self, terminal, attachment, size);
    }

    fn leave(&self, terminal: &TerminalId, attachment: &AttachmentId, reason: LeaveReason) {
        Hub::leave(self, terminal, attachment, reason);
    }

    fn close(&self) {
        Hub::close(self);
    }
}

/// Whether a terminal runs in an incarnation a view can open.
pub(crate) type Running =
    Arc<dyn Fn(TerminalId) -> Answer<'static, Result<bool, String>> + Send + Sync>;

/// What every terminal stream shares.
#[derive(Clone)]
pub(crate) struct Streams {
    pub(crate) views: Arc<dyn Views>,
    pub(crate) running: Running,
    pub(crate) protocol_id: Arc<str>,
    /// What every closing stream may still hold, together.
    pub(crate) closing: Arc<ClosingBudget>,
    /// Where each socket is served, which the daemon's drain waits for.
    pub(crate) tasks: TaskTracker,
    /// Where the hub does its own work.
    pub(crate) hub: TaskTracker,
}

impl Streams {
    /// The views of terminals on `runtime`, if there is one, recorded in `store`, each socket served
    /// on `tracker`; what they do ends at `stop`.
    pub(crate) fn on_holders(
        store: &Writer,
        runtime: Option<Arc<HolderRuntime>>,
        shells: &Arc<Shells>,
        tracker: &TaskTracker,
        stop: &CancellationToken,
    ) -> Option<Self> {
        let log = StoreLog::new(
            store.clone(),
            Arc::clone(shells),
            tracker.clone(),
            stop.clone(),
        );
        let streams = holder::HolderStreams::new(store.clone(), runtime?);
        // The hub's own work, which outlasts the sockets it serves until it is closed.
        let hub = TaskTracker::new();
        let views = Hub::new(streams, log, hub::HubOptions::default(), hub.clone());
        let reads = store.clone();
        Some(Self {
            views: Arc::new(views),
            running: Arc::new(move |terminal| {
                let store = reads.clone();
                Box::pin(async move {
                    holder::recorded(&store, &terminal)
                        .await
                        .map(|found| found.is_some())
                })
            }),
            protocol_id: Arc::from(bazhen_protocol::id::protocol_id()),
            closing: ClosingBudget::new(MAX_CLOSING_BYTES),
            tasks: tracker.clone(),
            hub,
        })
    }

    /// Closes every stream, a parked one without waiting out its linger.
    pub(crate) fn close(&self) {
        self.views.close();
        self.hub.close();
    }

    /// Waits up to `within` for the hub's work to finish, once the streams are closed.
    pub(crate) async fn wait(&self, within: std::time::Duration) {
        let _ = tokio::time::timeout(within, self.hub.wait()).await;
    }
}

impl fmt::Debug for Streams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Streams")
            .field("protocol_id", &self.protocol_id)
            .field("closing", &self.closing)
            .finish_non_exhaustive()
    }
}

/// One socket's lot: when it is to end, and how often it is pinged.
#[derive(Debug, Clone)]
pub(crate) struct How {
    pub(crate) stop: CancellationToken,
    /// For a paired device's view, how it ends: cut once the device is revoked or lapses.
    pub(crate) device: Option<Cut>,
    /// What the view is on, as [`seen_on`] names it.
    pub(crate) seen_on: String,
    pub(crate) heartbeat: Heartbeat,
}

/// What a view is on, as the terminal's other views are told when it drives: the name its device
/// was paired with. No gate runs on the daemon's own socket, so a view from there has no viewer,
/// and is the CLI's.
fn seen_on(viewer: Option<&paired::Viewer>) -> String {
    match viewer {
        Some(viewer) => viewer.name.clone(),
        None => "the CLI".to_owned(),
    }
}

/// The terminal stream. A request that isn't an upgrade reaches no route, as on the TypeScript
/// daemon; nor does one to a daemon that runs no terminals.
pub(crate) async fn stream(
    State(shared): State<Shared>,
    PathId(terminal): PathId,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
    held: Option<Extension<Held>>,
    viewer: Option<Extension<paired::Viewer>>,
) -> Response {
    let (Ok(upgrade), Some(streams)) = (upgrade, shared.streams.clone()) else {
        return not_found();
    };
    let viewer = viewer.map(|Extension(viewer)| viewer);
    let seen_on = seen_on(viewer.as_ref());
    // A device's view is held, to close when the device is revoked or lapses.
    let device = match viewer {
        Some(paired::Viewer { id, .. }) => {
            Some(shared.pairing.holds.hold(id.as_str(), shared.stop.token()))
        }
        None => None,
    };
    let how = How {
        stop: shared.stop.token().clone(),
        device: device.as_ref().map(|hold| hold.cut().clone()),
        seen_on,
        heartbeat: shared.heartbeat,
    };
    upgrade
        .protocols([crate::paired::SUBPROTOCOL])
        .max_message_size(STREAM_FRAME_MAX_BYTES)
        .max_frame_size(STREAM_FRAME_MAX_BYTES)
        .on_upgrade(move |socket| async move {
            let tasks = streams.tasks.clone();
            tasks.spawn(async move {
                let (_device, _held) = (device, held);
                let (sink, heard) = socket.split();
                serve(sink, heard, terminal, streams, how).await;
            });
        })
}

/// A view's attachment, which it leaves once dropped, as it is however its socket ends.
struct Leaving {
    views: Arc<dyn Views>,
    terminal: TerminalId,
    id: AttachmentId,
    reason: LeaveReason,
}

impl Drop for Leaving {
    fn drop(&mut self) {
        self.views.leave(&self.terminal, &self.id, self.reason);
    }
}

/// A socket closing: its place in the budget, and when it is ended whatever it holds.
struct Closing {
    place: Place,
    by: Instant,
}

/// What a view that can't go on is told.
struct Refusal {
    code: StreamErrorCode,
    message: String,
}

impl Refusal {
    /// One that asking again won't change.
    fn refused(message: String) -> Self {
        Self {
            code: StreamErrorCode::Refused,
            message,
        }
    }
}

/// A view joining: the terminal it joined and its attachment, or what it is to be told.
type Joining = Pin<Box<dyn Future<Output = Result<(TerminalId, Attachment), Refusal>> + Send>>;

/// What the route sends itself, ahead of nothing the hub has queued. A pong, and the heartbeat's
/// ping, is queued at most once until the writer takes it, so a peer that pings without reading
/// what it is sent grows nothing: the one pong queued answers every ping before it.
enum Own {
    Frame(Message),
    Pong,
    Ping,
}

/// Whether a pong, and a ping, is queued and not yet taken by the writer.
#[derive(Debug, Default)]
struct Queued {
    pong: AtomicBool,
    ping: AtomicBool,
}

impl Queued {
    fn of(&self, own: &Own) -> Option<&AtomicBool> {
        match own {
            Own::Frame(_) => None,
            Own::Pong => Some(&self.pong),
            Own::Ping => Some(&self.ping),
        }
    }
}

/// The queue of what the route sends itself: its end and the writer's.
fn own_queue() -> (Ours, Mine) {
    let (tx, rx) = mpsc::unbounded_channel();
    let queued = Arc::new(Queued::default());
    (
        Ours {
            tx,
            queued: Arc::clone(&queued),
        },
        Mine { rx, queued },
    )
}

/// The route's end of what it sends itself.
struct Ours {
    tx: mpsc::UnboundedSender<Own>,
    queued: Arc<Queued>,
}

impl Ours {
    /// Queues `own` for the writer, unless it is a pong or a ping one is already queued for.
    fn send(&self, own: Own) {
        if self
            .queued
            .of(&own)
            .is_some_and(|queued| queued.swap(true, Ordering::AcqRel))
        {
            return;
        }
        // The writer goes only once the socket is done with, so nothing sent here is lost.
        let _ = self.tx.send(own);
    }
}

/// The writer's end of what the route sends itself.
struct Mine {
    rx: mpsc::UnboundedReceiver<Own>,
    queued: Arc<Queued>,
}

impl Mine {
    /// What the route sends next; a pong or a ping taken may be queued again.
    async fn recv(&mut self) -> Option<Own> {
        let own = self.rx.recv().await?;
        if let Some(queued) = self.queued.of(&own) {
            queued.store(false, Ordering::Release);
        }
        Some(own)
    }
}

fn text(frame: &StreamServerFrame) -> Option<Message> {
    match serde_json::to_string(frame) {
        Ok(text) => Some(Message::Text(text.into())),
        Err(err) => {
            tracing::error!("bazhen: can't write a stream's frame: {err}");
            None
        }
    }
}

/// Resolves once `token` is cancelled, and never without one.
async fn cancelled(token: Option<&CancellationToken>) {
    match token {
        Some(token) => token.cancelled().await,
        None => std::future::pending().await,
    }
}

/// Resolves once `device` has ended, and never for a view that isn't a device's.
async fn device_ended(device: Option<&Cut>) {
    match device {
        Some(device) => device.ended().await,
        None => std::future::pending().await,
    }
}

/// Whether `device` is a device's view that has been cut, which is sent nothing more but its
/// close.
fn is_cut(device: Option<&Cut>) -> bool {
    device.is_some_and(Cut::is_cut)
}

async fn until(by: Option<Instant>) {
    match by {
        Some(by) => tokio::time::sleep_until(by).await,
        None => std::future::pending().await,
    }
}

async fn joined(joining: &mut Option<Joining>) -> Result<(TerminalId, Attachment), Refusal> {
    match joining {
        Some(joining) => joining.as_mut().await,
        None => std::future::pending().await,
    }
}

/// Whether a terminal runs, then the view joined to it, or what it is to be told it isn't.
async fn join(
    views: Arc<dyn Views>,
    running: Running,
    terminal: TerminalId,
    viewer: Viewer,
    size: Size,
    resumes: Option<Resumes>,
) -> Result<(TerminalId, Attachment), Refusal> {
    match running(terminal.clone()).await {
        Ok(true) => {}
        Ok(false) => {
            return Err(Refusal::refused(format!("no running terminal {terminal}")));
        }
        Err(err) => {
            return Err(Refusal::refused(format!(
                "attach failed: {}",
                failure_detail(&err)
            )));
        }
    }
    views
        .join(terminal.clone(), viewer, size, resumes)
        .await
        .map(|attachment| (terminal, attachment))
        .map_err(|err| Refusal {
            code: err.code(),
            message: match err {
                JoinError::Refused(message) | JoinError::NotNow(message) => message,
                err => format!("attach failed: {}", failure_detail(&err.to_string())),
            },
        })
}

/// One socket's view, as what it says moves it.
struct View<'a> {
    streams: &'a Streams,
    how: &'a How,
    terminal: String,
    /// What the route itself sends, ahead of nothing the hub has queued.
    own: Ours,
    /// The hub's end of the view's queue, until the view joins with it.
    outbox: Option<Outbox>,
    unsent: Unsent,
    said_hello: bool,
    joining: Option<Joining>,
    leaving: Option<Leaving>,
    closing: Option<Closing>,
}

impl View<'_> {
    fn send(&self, message: Message) {
        self.own.send(Own::Frame(message));
    }

    fn leave(&mut self) {
        self.leaving = None;
    }

    /// The socket begins to close, given until the heartbeat would end it to send what it holds.
    fn closing(&mut self) {
        if self.closing.is_none() {
            self.closing = Some(Closing {
                place: self.streams.closing.close(self.unsent.clone()),
                by: Instant::now() + self.how.heartbeat.close_within(),
            });
        }
    }

    fn close(&mut self, code: Option<u16>) {
        let frame = code.map(|code| CloseFrame {
            code,
            reason: "".into(),
        });
        self.send(Message::Close(frame));
        self.closing();
    }

    fn refuse(&mut self, Refusal { code, message }: Refusal) {
        if let Some(error) = text(&StreamServerFrame::Error { code, message }) {
            self.send(error);
        }
        self.close(None);
    }

    /// The socket closes as the daemon stops or its device's stream ends: with the device's close
    /// if it was cut, though the daemon stops too. A cut view leaves now, not once its close is
    /// sent, as the close may sit behind output its peer isn't reading.
    fn end(&mut self) {
        let device = self.how.device.as_ref();
        if is_cut(device) {
            self.leave();
        }
        self.close(Some(device.map_or(close_code::AWAY, Cut::close_code)));
    }

    /// The view joined, or was refused. One that joined while its socket closes leaves at once;
    /// one whose queue the hub has already let go of closes.
    fn joined(&mut self, joined: Result<(TerminalId, Attachment), Refusal>, drained: bool) {
        self.joining = None;
        match joined {
            Ok((terminal, attachment)) => {
                let leaving = Leaving {
                    views: Arc::clone(&self.streams.views),
                    terminal,
                    id: attachment.id,
                    reason: LeaveReason::ClientClosed,
                };
                if self.closing.is_none() {
                    self.leaving = Some(leaving);
                } else if drained {
                    self.close(None);
                }
            }
            Err(refusal) => self.refuse(refusal),
        }
    }

    fn heard(&mut self, message: Message) {
        match message {
            Message::Text(frame) => match read(frame.as_str()) {
                Some(said) => self.said(said),
                None => self.refuse(Refusal::refused("unreadable frame".to_owned())),
            },
            Message::Binary(input) => {
                if let Some(at) = &self.leaving {
                    self.streams.views.write(&at.terminal, &at.id, &input);
                }
            }
            _ => {}
        }
    }

    fn said(&mut self, said: Said) {
        let views = &self.streams.views;
        match (said, &self.leaving) {
            (
                Said::Hello {
                    protocol_id,
                    mode,
                    size,
                    resumes,
                },
                _,
            ) => self.hello(protocol_id.as_deref(), mode, size, resumes),
            (Said::Ping, _) => self.own.send(Own::Pong),
            (Said::Resize(size), Some(at)) => views.resize(&at.terminal, &at.id, size),
            (Said::Engage, Some(at)) => views.engage(&at.terminal, &at.id),
            (Said::Epoch(epoch), Some(at)) => views.declare_epoch(&at.terminal, &at.id, epoch),
            (Said::Shown(shown), Some(at)) => views.show(&at.terminal, &at.id, shown),
            (Said::Resize(_) | Said::Engage | Said::Epoch(_) | Said::Shown(_), None) => {}
        }
    }

    /// A view's first hello joins it; any other is ignored.
    fn hello(
        &mut self,
        protocol_id: Option<&str>,
        mode: AttachmentMode,
        size: Size,
        resumes: Option<Resumes>,
    ) {
        if std::mem::replace(&mut self.said_hello, true) {
            return;
        }
        if protocol_id != Some(&*self.streams.protocol_id) {
            return self.refuse(Refusal::refused(ANOTHER_PAGE.to_owned()));
        }
        let (Some(terminal), Some(outbox)) =
            (TerminalId::parse(&self.terminal), self.outbox.take())
        else {
            return self.refuse(Refusal::refused(format!(
                "no running terminal {}",
                self.terminal
            )));
        };
        let viewer = Viewer {
            mode,
            seen_on: self.how.seen_on.clone(),
            outbox,
        };
        self.joining = Some(Box::pin(join(
            Arc::clone(&self.streams.views),
            Arc::clone(&self.streams.running),
            terminal,
            viewer,
            size,
            resumes,
        )));
    }
}

/// Hears what is left in the socket of a view that can't be sent to any more, so what was typed just
/// before the view went is still typed. Reads until the socket ends: input can be there before the
/// runtime knows of it, so a read that finds none yet doesn't mean there is none. Bounded, for a
/// peer that is still there, and stops as the daemon does or the view's device is revoked.
async fn hear_the_last<E>(
    view: &mut View<'_>,
    mut heard: Pin<&mut impl Stream<Item = Result<Message, E>>>,
) {
    let how = view.how;
    let by = Instant::now() + LAST_WITHIN;
    let mut left = MOST_LAST_BYTES;
    for _ in 0..MOST_LAST_FRAMES {
        if view.closing.is_some() {
            return;
        }
        let message = tokio::select! {
            biased;
            () = how.stop.cancelled() => return,
            () = device_ended(how.device.as_ref()) => return,
            () = until(Some(by)) => return,
            message = heard.next() => message,
        };
        let Some(Ok(message)) = message else {
            return;
        };
        let len = match &message {
            Message::Text(text) => text.len(),
            Message::Binary(data) | Message::Ping(data) | Message::Pong(data) => data.len(),
            Message::Close(_) => return,
        };
        let Some(after) = left.checked_sub(len) else {
            return;
        };
        left = after;
        view.heard(message);
    }
}

/// Serves one socket: sends on `sink` and hears from `heard` until it ends, leaving the view's
/// attachment, if it joined, as it does. A close the route sends goes after what the hub queued
/// before it, and the view leaves its attachment once that close is sent, or at once when its
/// device is revoked, so a peer that never answers, or never reads, holds no lease. A revoked
/// device's view is sent nothing more but its close, whatever was queued for it. The socket
/// then waits, reading what the peer still sends, for the
/// peer's close, as long as the close may take: dropped at once, unread input would reset the
/// connection under its last frames. A close that answers the peer's ends it once sent. Once a send
/// fails, only what is left in the socket is heard.
pub(crate) async fn serve<E>(
    sink: impl Sink<Message> + Send,
    heard: impl Stream<Item = Result<Message, E>> + Send,
    terminal: String,
    streams: Streams,
    how: How,
) {
    let (own, mine) = own_queue();
    let (outbox, inbox) = view::queue(MOST_UNSENT);
    let (released, unsent, quiet) = (inbox.released(), inbox.unsent(), inbox.timed_out());
    let (drained_tx, mut drained) = oneshot::channel();
    let mut writing = pin!(write(sink, mine, inbox, drained_tx, how.device.clone()));
    let mut view = View {
        streams: &streams,
        how: &how,
        terminal,
        own,
        outbox: Some(outbox),
        unsent: unsent.clone(),
        said_hello: false,
        joining: None,
        leaving: None,
        closing: None,
    };
    let mut pulse = Pulse::new(how.heartbeat.patience);
    let every = how.heartbeat.every;
    let mut beat = tokio::time::interval_at(Instant::now() + every, every);
    beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut heard = pin!(heard);
    let (mut was_released, mut was_drained) = (false, false);
    // Whether the route's close has been sent, and whether the peer's has been heard: once both
    // have, the socket is done with.
    let (mut closed, mut peer_closed) = (false, false);
    loop {
        let open = view.closing.is_none();
        tokio::select! {
            biased;
            wrote = &mut writing, if !closed => match wrote {
                Wrote::Closed if peer_closed => return,
                Wrote::Closed => {
                    closed = true;
                    view.leave();
                }
                Wrote::Failed => return hear_the_last(&mut view, heard.as_mut()).await,
            },
            () = cancelled(view.closing.as_ref().map(|c| c.place.ended())) => return,
            () = until(view.closing.as_ref().map(|c| c.by)) => return,
            () = how.stop.cancelled(), if open => view.end(),
            () = device_ended(how.device.as_ref()), if open => view.end(),
            joined = joined(&mut view.joining) => view.joined(joined, was_drained),
            // The hub let go of the view: it closes once what it was given is sent.
            () = released.cancelled(), if !was_released => {
                was_released = true;
                view.closing();
            }
            sent = &mut drained, if !was_drained => {
                was_drained = true;
                if sent.is_ok() && view.joining.is_none() {
                    view.close(None);
                }
            }
            message = heard.next() => match message {
                None | Some(Err(_)) => return,
                // The peer's answer to the route's close, or a close of its own.
                Some(Ok(Message::Close(_))) if closed => return,
                Some(Ok(Message::Close(_))) => {
                    peer_closed = true;
                    view.leave();
                    view.close(None);
                }
                Some(Ok(message)) if open => {
                    pulse.heard();
                    view.heard(message);
                }
                // Read while the socket closes, only so the peer's input isn't left unread.
                Some(Ok(_)) => {}
            },
            _ = beat.tick(), if open => match pulse.beat(unsent.get()) {
                Beat::Ping => view.own.send(Own::Ping),
                Beat::Gone => {
                    // A view still joining is ended as timed out by the hub, as it lets go.
                    quiet.timed_out();
                    if let Some(leaving) = &mut view.leaving {
                        leaving.reason = LeaveReason::TimedOut;
                    }
                    return;
                }
            },
        }
    }
}

/// The socket's sink, which sends what the hub queues and what the route sends itself.
struct Socket<S>(Pin<Box<S>>);

impl<S: Sink<Message> + Send> ViewSocket for Socket<S> {
    type Error = ();

    async fn output(&mut self, output: Vec<u8>) -> Result<(), ()> {
        self.send(Message::Binary(output.into())).await
    }

    async fn frame(&mut self, frame: &StreamServerFrame) -> Result<(), ()> {
        let Some(message) = text(frame) else {
            return Ok(());
        };
        self.send(message).await
    }
}

impl<S: Sink<Message> + Send> Socket<S> {
    async fn send(&mut self, message: Message) -> Result<(), ()> {
        self.0.send(message).await.map_err(drop)
    }
}

/// How the writer ended: the route's close sent, or a send failed.
#[derive(Debug, PartialEq, Eq)]
enum Wrote {
    Closed,
    Failed,
}

/// Sends what the hub queues for the view, saying once it has all been sent, and what the route
/// sends itself, until the route's close is sent or a send fails; then flushes, which sends the
/// answer the socket queued to a client's close. What the hub queued before the route's close goes
/// ahead of it, unless `device` is cut: from then on, nothing is sent but the close.
async fn write(
    sink: impl Sink<Message> + Send,
    mut mine: Mine,
    mut inbox: Inbox,
    drained: oneshot::Sender<()>,
    device: Option<Cut>,
) -> Wrote {
    let mut socket = Socket(Box::pin(sink));
    let mut drained = Some(drained);
    let wrote = loop {
        tokio::select! {
            biased;
            own = mine.recv() => {
                let Some(own) = own else {
                    break Wrote::Failed;
                };
                let message = match own {
                    Own::Frame(message) => message,
                    Own::Pong => match text(&StreamServerFrame::Pong) {
                        Some(pong) => pong,
                        None => continue,
                    },
                    Own::Ping => Message::Ping(Bytes::new()),
                };
                let close = matches!(message, Message::Close(_));
                if !close && is_cut(device.as_ref()) {
                    continue;
                }
                if close && !write_queued(&mut inbox, &mut socket, device.as_ref()).await {
                    break Wrote::Failed;
                }
                if socket.send(message).await.is_err() {
                    break Wrote::Failed;
                }
                if close {
                    break Wrote::Closed;
                }
            }
            out = inbox.recv(), if drained.is_some() => match out {
                // Dropped unsent, it counts as sent.
                Some(_) if is_cut(device.as_ref()) => {}
                Some(out) => {
                    if write_one(out, &mut socket).await.is_err() {
                        break Wrote::Failed;
                    }
                }
                None => {
                    if let Some(drained) = drained.take() {
                        let _ = drained.send(());
                    }
                }
            },
        }
    };
    let _ = socket.0.flush().await;
    wrote
}

/// Writes what the hub has queued so far, until `device` is cut; false if a send fails.
async fn write_queued<S: Sink<Message> + Send>(
    inbox: &mut Inbox,
    socket: &mut Socket<S>,
    device: Option<&Cut>,
) -> bool {
    while let Some(out) = inbox.try_recv() {
        if is_cut(device) {
            break;
        }
        if write_one(out, socket).await.is_err() {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    //! The route over the hub's fake runtime, each socket in-process: what the client says goes
    //! in on one channel, what it is sent comes out on another.

    use std::convert::Infallible;

    use bazhen_holder_proto::body::{Cols, Rows};

    use super::*;
    use crate::stream::closing::MAX_CLOSING_BYTES;
    use crate::stream::hub::HubOptions;
    use crate::stream::testing::{Fake, Log};
    use crate::testing::{paused, runtime};

    fn size(cols: u64, rows: u64) -> Size {
        Size {
            cols: Cols::new(cols).unwrap(),
            rows: Rows::new(rows).unwrap(),
        }
    }

    const WAIT: Duration = Duration::from_secs(5);
    const BUILD: &str = "this-build";

    fn terminal() -> TerminalId {
        TerminalId::mint(1, [7; 16])
    }

    fn hello(protocol_id: &str, mode: &str) -> String {
        format!(
            r#"{{"type":"hello","protocolId":"{protocol_id}","mode":"{mode}","cols":80,"rows":24}}"#
        )
    }

    /// A ping every `every`, patient for one beat.
    fn how(every: Duration) -> How {
        How {
            stop: CancellationToken::new(),
            device: None,
            seen_on: "the CLI".to_owned(),
            heartbeat: Heartbeat { every, patience: 1 },
        }
    }

    fn quiet() -> How {
        how(Duration::from_secs(60))
    }

    /// The route over a fake terminal, which runs as `running` says.
    struct Served {
        fake: Fake,
        log: Log,
        streams: Streams,
    }

    impl Served {
        fn new(
            running: impl Fn(&TerminalId) -> Result<bool, String> + Send + Sync + 'static,
        ) -> Self {
            let (fake, log) = (Fake::new(size(80, 24), "", 0), Log::default());
            let hub = Hub::new(
                fake.clone(),
                log.clone(),
                HubOptions::default(),
                TaskTracker::new(),
            );
            let running = Arc::new(running);
            Self {
                fake,
                log,
                streams: Streams {
                    views: Arc::new(hub),
                    running: Arc::new(move |id| Box::pin(std::future::ready(running(&id)))),
                    protocol_id: Arc::from(BUILD),
                    closing: ClosingBudget::new(MAX_CLOSING_BYTES),
                    tasks: TaskTracker::new(),
                    hub: TaskTracker::new(),
                },
            }
        }

        fn running() -> Self {
            Self::new(|id| Ok(*id == terminal()))
        }

        /// A client that answers the route's close with its own, as a WebSocket peer does.
        fn open(&self, terminal: &str, how: How) -> Client {
            self.open_answering(terminal, how, true)
        }

        fn open_answering(&self, terminal: &str, how: How, answers_close: bool) -> Client {
            self.open_through(terminal, how, answers_close, Stall::default())
        }

        /// A client that answers the route's close, whose socket takes no output while `stall`
        /// holds it, as a peer that has stopped reading does.
        fn open_stalling(&self, terminal: &str, how: How, stall: &Stall) -> Client {
            self.open_through(terminal, how, true, stall.clone())
        }

        fn open_through(
            &self,
            terminal: &str,
            how: How,
            answers_close: bool,
            stall: Stall,
        ) -> Client {
            let (says, from_client) = mpsc::unbounded_channel::<Result<Message, Infallible>>();
            let (to_client, hears) = mpsc::unbounded_channel();
            let answer = says.clone();
            let sink = futures_util::sink::unfold(
                (to_client, answer),
                move |(to, answer), message: Message| {
                    let stall = stall.clone();
                    async move {
                        if stall.holds(&message) {
                            stall.wait().await;
                        }
                        if answers_close && matches!(message, Message::Close(_)) {
                            let _ = answer.send(Ok(Message::Close(None)));
                        }
                        to.send(message).map(|()| (to, answer)).map_err(drop)
                    }
                },
            );
            let said = futures_util::stream::unfold(from_client, |mut from| async move {
                from.recv().await.map(|message| (message, from))
            });
            let streams = self.streams.clone();
            self.streams
                .tasks
                .spawn(serve(sink, said, terminal.to_owned(), streams, how));
            Client {
                says,
                hears,
                output: vec![],
            }
        }

        /// Whether every socket's task ended within the wait.
        async fn ended(&self) -> bool {
            self.streams.tasks.close();
            tokio::time::timeout(WAIT, self.streams.tasks.wait())
                .await
                .is_ok()
        }

        /// What the hub recorded of views ending.
        fn ends(&self) -> Vec<String> {
            let ended = self.log.events().into_iter();
            ended.filter(|event| event.starts_with("ended ")).collect()
        }
    }

    /// Whether a socket takes the output, and the frames, it is sent, and whether it has stopped
    /// on some.
    #[derive(Clone, Default)]
    struct Stall {
        held: Arc<AtomicBool>,
        frames: Arc<AtomicBool>,
        waiting: Arc<AtomicBool>,
        freed: Arc<tokio::sync::Notify>,
    }

    impl Stall {
        /// Holds the output the socket is sent from now on.
        fn hold(&self) {
            self.held.store(true, Ordering::Release);
        }

        /// Holds the text frames the socket is sent from now on, as well as its output.
        fn hold_frames(&self) {
            self.frames.store(true, Ordering::Release);
            self.hold();
        }

        /// Whether `message` waits to be freed, if the socket is held.
        fn holds(&self, message: &Message) -> bool {
            match message {
                Message::Binary(_) => true,
                Message::Text(_) => self.frames.load(Ordering::Acquire),
                _ => false,
            }
        }

        fn free(&self) {
            self.held.store(false, Ordering::Release);
            self.freed.notify_waiters();
        }

        /// Whether a send is waiting to be freed.
        fn waiting(&self) -> bool {
            self.waiting.load(Ordering::Acquire)
        }

        async fn wait(&self) {
            while self.held.load(Ordering::Acquire) {
                let freed = self.freed.notified();
                tokio::pin!(freed);
                freed.as_mut().enable();
                if !self.held.load(Ordering::Acquire) {
                    break;
                }
                self.waiting.store(true, Ordering::Release);
                freed.await;
            }
            self.waiting.store(false, Ordering::Release);
        }
    }

    struct Client {
        says: mpsc::UnboundedSender<Result<Message, Infallible>>,
        hears: mpsc::UnboundedReceiver<Message>,
        /// The output heard after the snapshot, as `next` passes it.
        output: Vec<u8>,
    }

    impl Client {
        fn say(&self, frame: &str) {
            let _ = self.says.send(Ok(Message::Text(frame.into())));
        }

        fn send(&self, message: Message) {
            let _ = self.says.send(Ok(message));
        }

        /// The next text frame by `by`, past output and pings, or what came instead.
        async fn next(&mut self, by: tokio::time::Instant) -> Heard {
            loop {
                match tokio::time::timeout_at(by, self.hears.recv()).await {
                    Err(_) => return Heard::Nothing,
                    Ok(None) => return Heard::Ended,
                    Ok(Some(Message::Text(text))) => {
                        return Heard::Frame(serde_json::from_str(&text).unwrap());
                    }
                    Ok(Some(Message::Close(close))) => return Heard::Closed(close),
                    Ok(Some(Message::Binary(output))) => self.output.extend_from_slice(&output),
                    Ok(Some(_)) => {}
                }
            }
        }

        /// Every text frame heard within the wait, and what ended them.
        async fn until_closed(&mut self) -> (Vec<StreamServerFrame>, Heard) {
            let by = tokio::time::Instant::now() + WAIT;
            let mut frames = vec![];
            loop {
                match self.next(by).await {
                    Heard::Frame(frame) => frames.push(frame),
                    other => return (frames, other),
                }
            }
        }

        /// Says hello, and waits to be told the view is attached.
        async fn attached(&mut self, mode: &str) -> AttachmentId {
            self.say(&hello(BUILD, mode));
            self.until(|frame| match frame {
                StreamServerFrame::Attached { attachment_id, .. } => Some(attachment_id),
                _ => None,
            })
            .await
            .unwrap_or_else(|heard| panic!("the view was never attached: {heard:?}"))
        }

        /// The first frame within the wait that `pick` keeps, or what came instead.
        async fn until<T>(
            &mut self,
            pick: impl Fn(StreamServerFrame) -> Option<T>,
        ) -> Result<T, Heard> {
            let by = tokio::time::Instant::now() + WAIT;
            loop {
                match self.next(by).await {
                    Heard::Frame(frame) => {
                        if let Some(picked) = pick(frame) {
                            return Ok(picked);
                        }
                    }
                    other => return Err(other),
                }
            }
        }
    }

    /// What a client heard within a wait: a text frame, the close, the stream ending without
    /// one, or nothing at all. A value, so a test waiting on a frame that never comes fails its
    /// own assertion rather than its wait.
    #[derive(Debug, PartialEq)]
    enum Heard {
        Frame(StreamServerFrame),
        Closed(Option<CloseFrame>),
        Ended,
        Nothing,
    }

    impl Heard {
        /// The code of the close heard, if a close with one was.
        fn code(&self) -> Option<u16> {
            match self {
                Self::Closed(Some(close)) => Some(close.code),
                _ => None,
            }
        }
    }

    /// `read` as soon as `done` says it is done, or as it is once a wait has passed.
    async fn once<T>(read: impl Fn() -> T, done: impl Fn(&T) -> bool) -> T {
        let until = Instant::now() + WAIT;
        loop {
            let value = read();
            if done(&value) || Instant::now() > until {
                return value;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn ended(attachment: &AttachmentId, reason: &str) -> Vec<String> {
        vec![format!("ended {attachment} {reason}")]
    }

    fn error(message: &str) -> StreamServerFrame {
        StreamServerFrame::Error {
            code: StreamErrorCode::Refused,
            message: message.to_owned(),
        }
    }

    #[test]
    fn names_what_a_view_is_on_by_its_paired_device_or_how_it_reached_the_daemon() {
        let phone = paired::Viewer {
            id: bazhen_protocol::ids::DeviceId::mint(1, [1; 16]),
            name: "Phone".to_owned(),
        };
        assert_eq!([Some(&phone), None].map(seen_on), ["Phone", "the CLI"]);
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn attaches_a_view_that_says_hello_and_answers_its_ping() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let mut client = served.open(terminal().as_str(), quiet());
            client.attached("observe").await;
            client.say(r#"{"type":"ping"}"#);
            let pong = client
                .until(|frame| (frame == StreamServerFrame::Pong).then_some(frame))
                .await;
            assert_eq!(pong, Ok(StreamServerFrame::Pong));
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_a_page_from_another_build_with_an_error_then_closes() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let mut client = served.open(terminal().as_str(), quiet());
            client.say(&hello("another-build", "observe"));
            let refused = client.until_closed().await;
            assert_eq!(refused, (vec![error(ANOTHER_PAGE)], Heard::Closed(None)));
            assert_eq!((served.ended().await, served.log.events()), (true, vec![]));
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_a_terminal_that_isnt_running_with_an_error_then_closes() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let other = TerminalId::mint(2, [8; 16]);
            let mut unknown = served.open(other.as_str(), quiet());
            let mut unnamed = served.open("not-a-terminal", quiet());
            let unread = Served::new(|_| Err("the store has closed".to_owned()));
            let mut unreadable = unread.open(terminal().as_str(), quiet());
            let mut refusals = vec![];
            for client in [&mut unknown, &mut unnamed, &mut unreadable] {
                client.say(&hello(BUILD, "observe"));
                refusals.push(client.until_closed().await);
            }
            assert_eq!(
                refusals,
                [
                    (
                        vec![error(&format!("no running terminal {other}"))],
                        Heard::Closed(None)
                    ),
                    (
                        vec![error("no running terminal not-a-terminal")],
                        Heard::Closed(None)
                    ),
                    (
                        vec![error("attach failed: the store has closed")],
                        Heard::Closed(None)
                    ),
                ]
            );
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_an_unreadable_frame_with_an_error_then_closes() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let mut client = served.open(terminal().as_str(), quiet());
            client.say(
                r#"{"type":"hello","protocolId":"this-build","mode":"observe","cols":1,"rows":24}"#,
            );
            assert_eq!(
                client.until_closed().await,
                (vec![error("unreadable frame")], Heard::Closed(None))
            );
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_a_view_once_its_terminal_has_gone_after_sending_what_it_was_given() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let mut client = served.open(terminal().as_str(), quiet());
            client.attached("observe").await;
            served.fake.vanish();
            let (frames, heard) = client.until_closed().await;
            let gone = StreamServerFrame::Ended {
                reason: bazhen_protocol::stream::EndedReason::Disconnected,
            };
            assert_eq!((frames.last(), heard), (Some(&gone), Heard::Closed(None)));
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn types_binary_frames_only_from_its_driver_into_the_terminal_and_resizes_it_as_it_asks() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let mut client = served.open(terminal().as_str(), quiet());
            client.attached("interactive").await;
            let mut observer = served.open(terminal().as_str(), quiet());
            observer.attached("observe").await;
            let mut other = served.open(terminal().as_str(), quiet());
            other.attached("interactive").await;
            for view in [&mut observer, &mut other] {
                view.send(Message::Binary(Bytes::from_static(b"no\r")));
                // Its pong comes once what it said before has been read.
                view.say(r#"{"type":"ping"}"#);
                view.until(|frame| (frame == StreamServerFrame::Pong).then_some(()))
                    .await
                    .unwrap_or_else(|heard| panic!("never answered its ping: {heard:?}"));
            }
            client.say(r#"{"type":"engage"}"#);
            let epoch = client
                .until(|frame| match frame {
                    StreamServerFrame::Lease {
                        driver: true,
                        epoch,
                        ..
                    } => Some(epoch),
                    _ => None,
                })
                .await
                .unwrap_or_else(|heard| panic!("never made the driver: {heard:?}"));
            client.say(&format!(r#"{{"type":"epoch","epoch":{epoch}}}"#));
            client.send(Message::Binary(Bytes::from_static(b"ls\r")));
            client.say(r#"{"type":"resize","cols":100,"rows":30}"#);
            let resizes = once(|| served.fake.resizes(), |resizes| !resizes.is_empty()).await;
            assert_eq!(
                (served.fake.written(), resizes),
                (vec!["ls\r".to_owned()], vec![size(100, 30)])
            );
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn types_what_a_view_sends_right_after_it_engages_before_it_hears_its_lease() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let mut client = served.open(terminal().as_str(), quiet());
            client.attached("interactive").await;
            client.say(r#"{"type":"engage"}"#);
            client.send(Message::Binary(Bytes::from_static(b"ls\r")));
            let written = once(|| served.fake.written(), |written| !written.is_empty()).await;
            assert_eq!(written, vec!["ls\r".to_owned()]);
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn types_what_a_view_sent_before_it_went_though_a_send_to_it_fails_first() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let (driver, attachment, _observer) = driven(&served, quiet()).await;
            driver.say(r#"{"type":"ping"}"#);
            driver.send(Message::Binary(Bytes::from_static(b"ls\r")));
            drop(driver);
            let ends = once(|| served.ends(), |ends| !ends.is_empty()).await;
            assert_eq!(
                (served.fake.written(), ends),
                (vec!["ls\r".to_owned()], ended(&attachment, "client_closed"))
            );
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn types_nothing_a_view_that_may_not_type_sent_before_it_went_as_a_send_to_it_fails() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let (_driver, _, _observer) = driven(&served, quiet()).await;
            for mode in ["observe", "interactive"] {
                let mut view = served.open(terminal().as_str(), quiet());
                let attachment = view.attached(mode).await;
                view.say(r#"{"type":"ping"}"#);
                view.send(Message::Binary(Bytes::from_static(b"no\r")));
                drop(view);
                let end = ended(&attachment, "client_closed");
                let ends = once(|| served.ends(), |ends| ends.ends_with(&end)).await;
                assert_eq!(
                    (served.fake.written(), ends.last()),
                    (vec![], end.last()),
                    "{mode}"
                );
            }
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn leaves_the_terminal_once_the_client_closes() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let mut client = served.open(terminal().as_str(), quiet());
            let attachment = client.attached("observe").await;
            client.send(Message::Close(None));
            assert_eq!(
                (served.ended().await, served.ends()),
                (true, ended(&attachment, "client_closed"))
            );
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn leaves_the_terminal_timed_out_once_the_client_stops_answering_its_pings() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let mut client = served.open(terminal().as_str(), how(Duration::from_millis(300)));
            let attachment = client.attached("observe").await;
            assert_eq!(
                (served.ended().await, served.ends()),
                (true, ended(&attachment, "timed_out"))
            );
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_a_revoked_device_s_view_and_leaves_the_terminal() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let holds = crate::devices::Holds::default();
            let stop = CancellationToken::new();
            let hold = holds.hold("dev_1", &stop);
            let mut client = served.open(
                terminal().as_str(),
                How {
                    device: Some(hold.cut().clone()),
                    seen_on: "phone".to_owned(),
                    ..quiet()
                },
            );
            let attachment = client.attached("observe").await;
            holds.revoke("dev_1");
            let (_, heard) = client.until_closed().await;
            assert_eq!(heard.code(), Some(close_code::POLICY), "{heard:?}");
            assert_eq!(
                (served.ended().await, served.ends()),
                (true, ended(&attachment, "client_closed"))
            );
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_a_device_s_view_revoked_as_the_daemon_stops_as_revoked() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let holds = crate::devices::Holds::default();
            let stop = CancellationToken::new();
            let hold = holds.hold("dev_1", &stop);
            let mut client = served.open(
                terminal().as_str(),
                How {
                    stop: stop.clone(),
                    device: Some(hold.cut().clone()),
                    seen_on: "phone".to_owned(),
                    ..quiet()
                },
            );
            client.attached("observe").await;
            holds.revoke("dev_1");
            stop.cancel();
            let (_, heard) = client.until_closed().await;
            assert_eq!(heard.code(), Some(close_code::POLICY), "{heard:?}");
        });
    }

    /// A driver that never answers a close, opened as `how` says, and an observer of the same
    /// terminal that joined once the driver held the lease.
    async fn driven(served: &Served, how: How) -> (Client, AttachmentId, Client) {
        let mut driver = served.open_answering(terminal().as_str(), how, false);
        let attachment = driver.attached("interactive").await;
        driver.say(r#"{"type":"engage"}"#);
        driver
            .until(|frame| {
                matches!(frame, StreamServerFrame::Lease { driver: true, .. }).then_some(())
            })
            .await
            .unwrap_or_else(|heard| panic!("never made the driver: {heard:?}"));
        let mut observer = served.open(terminal().as_str(), quiet());
        observer.attached("observe").await;
        (driver, attachment, observer)
    }

    /// Whether `observer` heard the lease let go, what the hub recorded of views ending, and how
    /// many sockets are still served, once the driver's socket has closed.
    async fn let_go(served: &Served, observer: &mut Client) -> (bool, Vec<String>, usize) {
        let released = observer
            .until(|frame| {
                matches!(
                    frame,
                    StreamServerFrame::Lease {
                        driven: Some(false),
                        ..
                    }
                )
                .then_some(())
            })
            .await;
        let ends = once(|| served.ends(), |ends| !ends.is_empty()).await;
        (released.is_ok(), ends, served.streams.tasks.len())
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn leaves_the_terminal_once_a_revoked_device_s_close_is_sent_though_its_peer_never_answers() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let holds = crate::devices::Holds::default();
            let stop = CancellationToken::new();
            let hold = holds.hold("dev_1", &stop);
            let how = How {
                device: Some(hold.cut().clone()),
                seen_on: "phone".to_owned(),
                ..quiet()
            };
            let (mut driver, attachment, mut observer) = driven(&served, how).await;
            holds.revoke("dev_1");
            let (_, heard) = driver.until_closed().await;
            assert_eq!(heard.code(), Some(close_code::POLICY), "{heard:?}");
            assert_eq!(
                let_go(&served, &mut observer).await,
                (true, ended(&attachment, "client_closed"), 2)
            );
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn leaves_the_terminal_as_a_device_is_revoked_though_output_it_never_reads_holds_its_close_back()
     {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let holds = crate::devices::Holds::default();
            let stop = CancellationToken::new();
            let hold = holds.hold("dev_1", &stop);
            let how = How {
                device: Some(hold.cut().clone()),
                seen_on: "phone".to_owned(),
                ..quiet()
            };
            let stall = Stall::default();
            let mut driver = served.open_stalling(terminal().as_str(), how, &stall);
            let attachment = driver.attached("interactive").await;
            driver.say(r#"{"type":"engage"}"#);
            let epoch = driver
                .until(|frame| match frame {
                    StreamServerFrame::Lease {
                        driver: true,
                        epoch,
                        ..
                    } => Some(epoch),
                    _ => None,
                })
                .await
                .unwrap_or_else(|heard| panic!("never made the driver: {heard:?}"));
            driver.say(&format!(r#"{{"type":"epoch","epoch":{epoch}}}"#));
            driver.send(Message::Binary(Bytes::from_static(b"ls\r")));
            let typed = once(|| served.fake.written(), |written| !written.is_empty()).await;
            assert_eq!(
                typed,
                vec!["ls\r".to_owned()],
                "it types while it is not revoked"
            );
            let mut observer = served.open(terminal().as_str(), quiet());
            observer.attached("observe").await;
            stall.hold();
            served.fake.print("output the driver never reads\r\n");
            assert!(
                once(|| stall.waiting(), |waiting| *waiting).await,
                "the driver's socket never stopped on its output"
            );
            holds.revoke("dev_1");
            let (released, ends, _) = let_go(&served, &mut observer).await;
            driver.send(Message::Binary(Bytes::from_static(b"rm\r")));
            driver.say(r#"{"type":"resize","cols":100,"rows":30}"#);
            driver.say(r#"{"type":"engage"}"#);
            stall.free();
            let (_, heard) = driver.until_closed().await;
            assert_eq!(heard.code(), Some(close_code::POLICY), "{heard:?}");
            assert!(
                String::from_utf8_lossy(&driver.output).contains("output the driver never reads"),
                "the output in flight as it was revoked never reached it: {:?}",
                driver.output
            );
            observer.send(Message::Close(None));
            let (later, _) = observer.until_closed().await;
            assert!(
                !later.iter().any(|frame| matches!(
                    frame,
                    StreamServerFrame::Lease {
                        driven: Some(true),
                        ..
                    }
                )),
                "the lease was driven again after the revoke: {later:?}"
            );
            assert_eq!(
                (released, ends, served.ended().await),
                (true, ended(&attachment, "client_closed"), true)
            );
            assert_eq!(
                (served.fake.written(), served.fake.resizes()),
                (vec!["ls\r".to_owned()], vec![]),
                "nothing it said after the revoke reached the terminal"
            );
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn sends_a_device_revoked_while_its_view_joins_nothing_of_the_join_but_its_close() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            // The first view takes the snapshot made as the stream opened; the next asks for one.
            let mut first = served.open(terminal().as_str(), quiet());
            first.attached("observe").await;
            served
                .fake
                .print("a screen the revoked device must not see\r\n");
            let holds = crate::devices::Holds::default();
            let hold = holds.hold("dev_1", &CancellationToken::new());
            let how = How {
                device: Some(hold.cut().clone()),
                seen_on: "phone".to_owned(),
                ..quiet()
            };
            let stall = Stall::default();
            let mut client = served.open_stalling(terminal().as_str(), how, &stall);
            stall.hold_frames();
            client.say(&hello(BUILD, "observe"));
            // The join queues the snapshot's start, geometry and lease, and its first piece,
            // together; the socket stops on the first of them.
            assert!(
                once(|| stall.waiting(), |waiting| *waiting).await,
                "the view never began to take its snapshot"
            );
            holds.revoke("dev_1");
            stall.free();
            let (frames, heard) = client.until_closed().await;
            let ends = once(|| served.ends(), |ends| !ends.is_empty()).await;
            assert_eq!(
                (
                    frames
                        .iter()
                        .map(|frame| matches!(frame, StreamServerFrame::SnapshotStart { .. }))
                        .collect::<Vec<_>>(),
                    client.output,
                    heard.code(),
                    ends.len()
                ),
                (vec![true], vec![], Some(close_code::POLICY), 1),
                "{frames:?}"
            );
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn leaves_the_terminal_once_its_refusal_of_a_joined_view_is_sent_though_its_peer_never_answers()
    {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let (mut driver, attachment, mut observer) = driven(&served, quiet()).await;
            driver.say("not a frame");
            let (_, heard) = driver.until_closed().await;
            assert_eq!(heard, Heard::Closed(None));
            assert_eq!(
                let_go(&served, &mut observer).await,
                (true, ended(&attachment, "client_closed"), 2)
            );
        });
    }

    /// The socket's router over `served`, listening on `rt`, and what stops it.
    fn listen(
        rt: &crate::testing::Runtime,
        served: &Served,
    ) -> (std::net::SocketAddr, crate::routes::Stop) {
        let stop = crate::routes::Stop::default();
        let mut shared = Shared::new(BUILD, stop.clone(), crate::writer::Writer::closed());
        shared.streams = Some(served.streams.clone());
        let listener = rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let address = listener.local_addr().unwrap();
        TaskTracker::new().spawn_on(
            crate::accept::serve_on(
                listener,
                crate::testing::without_the_callers_socket(crate::routes::socket_router(shared)),
                crate::accept::SOCKET,
                stop.token().clone(),
                TaskTracker::new(),
                || {},
            ),
            rt.handle(),
        );
        (address, stop)
    }

    type Dialled = tungstenite::WebSocket<std::net::TcpStream>;

    /// A client of the terminal's stream over TCP. Waits on the socket, so never on the runtime
    /// that serves it.
    fn dial(address: std::net::SocketAddr) -> Dialled {
        let tcp = std::net::TcpStream::connect(address).unwrap();
        tcp.set_read_timeout(Some(WAIT)).unwrap();
        // Else Nagle's algorithm may hold back what is sent, for a reset to drop unsent.
        tcp.set_nodelay(true).unwrap();
        let url = format!("ws://{address}/v1/terminals/{}/stream", terminal());
        let shook = tungstenite::client(url, tcp);
        let status = match &shook {
            Ok((_, response)) => Some(response.status().as_u16()),
            Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(response))) => {
                Some(response.status().as_u16())
            }
            Err(_) => None,
        };
        assert_eq!(
            status,
            Some(101),
            "the socket's router didn't upgrade the stream"
        );
        shook.unwrap().0
    }

    /// The first text frame `ws` hears that `pick` keeps.
    fn read_until<T>(ws: &mut Dialled, pick: impl Fn(StreamServerFrame) -> Option<T>) -> T {
        loop {
            if let tungstenite::Message::Text(text) = ws.read().unwrap()
                && let Some(picked) = pick(serde_json::from_str(&text).unwrap())
            {
                return picked;
            }
        }
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn serves_a_view_on_the_socket_s_router_from_a_task_of_its_own() {
        bazhen_test_signal::require_sandbox().unwrap();
        let served = Served::running();
        // Its workers serve the socket while this thread waits on it.
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map(crate::testing::Runtime::from)
            .unwrap();
        let (address, stop) = listen(&rt, &served);
        let mut ws = dial(address);
        ws.send(tungstenite::Message::text(hello(BUILD, "observe")))
            .unwrap();
        let attachment_id = read_until(&mut ws, |frame| match frame {
            StreamServerFrame::Attached { attachment_id, .. } => Some(attachment_id),
            _ => None,
        });
        ws.close(None).unwrap();
        while ws.read().is_ok() {}
        let all_ended = rt.block_on(served.ended());
        stop.now(crate::routes::Reason::Requested);
        assert_eq!(
            (all_ended, served.ends()),
            (true, ended(&attachment_id, "client_closed"))
        );
    }

    /// Whether a client over TCP had output unread as it typed a line and went, which made its close
    /// a reset, what was typed, and how its view ended. Until the line is sent the runtime hears
    /// nothing of it; `then` is what the terminal does before the runtime can.
    fn typed_before_a_reset(
        types: &[tungstenite::Message],
        then: impl FnOnce(&Served),
    ) -> (bool, Vec<String>, bool) {
        let served = Served::running();
        // Serves only while this thread waits on it.
        let rt = runtime();
        let (address, stop) = listen(&rt, &served);
        let dialled = rt.spawn_blocking(move || {
            let mut ws = dial(address);
            ws.send(tungstenite::Message::text(hello(BUILD, "interactive")))
                .unwrap();
            let attachment = read_until(&mut ws, |frame| match frame {
                StreamServerFrame::Attached { attachment_id, .. } => Some(attachment_id),
                _ => None,
            });
            ws.send(tungstenite::Message::text(r#"{"type":"engage"}"#))
                .unwrap();
            read_until(&mut ws, |frame| {
                matches!(frame, StreamServerFrame::Lease { driver: true, .. }).then_some(())
            });
            (ws, attachment)
        });
        let (mut ws, attachment) = rt.block_on(dialled).unwrap();
        ws.get_ref().set_nonblocking(true).unwrap();
        served.fake.print("output the client never reads\r\n");
        let unread = rt.block_on(once(
            || ws.get_ref().peek(&mut [0]).is_ok(),
            |unread| *unread,
        ));
        for message in types {
            ws.send(message.clone()).unwrap();
        }
        drop(ws);
        then(&served);
        let ends = rt.block_on(once(|| served.ends(), |ends| !ends.is_empty()));
        stop.now(crate::routes::Reason::Requested);
        let gone = ends == ended(&attachment, "client_closed");
        (unread, served.fake.written(), gone)
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn types_what_a_tcp_client_sent_before_it_reset_though_a_send_to_it_fails_first() {
        bazhen_test_signal::require_sandbox().unwrap();
        let types = [
            tungstenite::Message::text(r#"{"type":"ping"}"#),
            tungstenite::Message::binary(b"ls\r".to_vec()),
        ];
        assert_eq!(
            typed_before_a_reset(&types, |_| ()),
            (true, vec!["ls\r".to_owned()], true)
        );
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn types_what_a_tcp_client_sent_though_a_send_fails_before_the_runtime_knows_of_it() {
        bazhen_test_signal::require_sandbox().unwrap();
        let types = [tungstenite::Message::binary(b"ls\r".to_vec())];
        assert_eq!(
            typed_before_a_reset(&types, |served| served.fake.print("more\r\n")),
            (true, vec!["ls\r".to_owned()], true)
        );
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn gives_another_view_the_lease_at_once_while_it_hears_the_last_of_one_it_can_t_send_to() {
        bazhen_test_signal::require_sandbox().unwrap();
        // Time stands still while a view has something to do, so the last read never times out here.
        paused().block_on(async {
            let served = Served::running();
            let (driver, _, _observer) = driven(&served, quiet()).await;
            let mut other = served.open(terminal().as_str(), quiet());
            other.attached("interactive").await;
            let Client { says, hears, .. } = driver;
            drop(hears);
            let old =
                |input: &'static [u8]| says.send(Ok(Message::Binary(Bytes::from_static(input))));
            let _ = says.send(Ok(Message::Text(r#"{"type":"ping"}"#.into())));
            let _ = old(b"first\r");
            once(|| served.fake.written(), |typed| !typed.is_empty()).await;
            other.say(r#"{"type":"engage"}"#);
            let took = other
                .until(|frame| {
                    matches!(frame, StreamServerFrame::Lease { driver: true, .. }).then_some(())
                })
                .await;
            let _ = old(b"late\r");
            other.send(Message::Binary(Bytes::from_static(b"new\r")));
            let typed = once(|| served.fake.written(), |typed| typed.len() > 1).await;
            assert_eq!(
                (took, served.ends(), typed),
                (
                    Ok(()),
                    vec![],
                    vec!["first\r".to_owned(), "new\r".to_owned()]
                )
            );
        });
    }

    /// What `write` sends a socket from what the route queued itself and what the hub queued,
    /// and how it ended.
    async fn written(mine: Mine, inbox: Inbox) -> (Wrote, Vec<Message>) {
        written_to(mine, inbox, None).await
    }

    /// The same, for a device's view.
    async fn written_to(mine: Mine, inbox: Inbox, device: Option<Cut>) -> (Wrote, Vec<Message>) {
        let (to_client, mut hears) = mpsc::unbounded_channel();
        let sink = futures_util::sink::unfold(to_client, |to, message: Message| async move {
            to.send(message).map(|()| to).map_err(drop)
        });
        let (drained, _) = oneshot::channel();
        let wrote = write(sink, mine, inbox, drained, device).await;
        let mut sent = vec![];
        while let Ok(message) = hears.try_recv() {
            sent.push(message);
        }
        (wrote, sent)
    }

    #[test]
    fn queues_one_pong_and_one_ping_however_many_go_unsent() {
        runtime().block_on(async {
            let (ours, mine) = own_queue();
            let (_outbox, inbox) = view::queue(MOST_UNSENT);
            for _ in 0..1000 {
                ours.send(Own::Pong);
                ours.send(Own::Ping);
            }
            ours.send(Own::Frame(Message::Close(None)));
            let pong = text(&StreamServerFrame::Pong).unwrap();
            assert_eq!(
                written(mine, inbox).await,
                (
                    Wrote::Closed,
                    vec![pong, Message::Ping(Bytes::new()), Message::Close(None)]
                )
            );
        });
    }

    #[test]
    fn queues_a_pong_again_once_the_writer_has_taken_the_one_before() {
        runtime().block_on(async {
            let (ours, mut mine) = own_queue();
            ours.send(Own::Pong);
            let first = mine.recv().await;
            ours.send(Own::Pong);
            let again = mine.rx.try_recv().ok();
            assert_eq!(
                (
                    matches!(first, Some(Own::Pong)),
                    matches!(again, Some(Own::Pong))
                ),
                (true, true)
            );
        });
    }

    #[test]
    fn sends_what_the_hub_queued_before_the_route_s_close_ahead_of_it() {
        runtime().block_on(async {
            let (ours, mine) = own_queue();
            let (outbox, inbox) = view::queue(MOST_UNSENT);
            outbox.send(b"one".to_vec()).unwrap();
            outbox.send(b"two".to_vec()).unwrap();
            ours.send(Own::Frame(Message::Close(None)));
            assert_eq!(
                written(mine, inbox).await,
                (
                    Wrote::Closed,
                    vec![
                        Message::Binary(Bytes::from_static(b"one")),
                        Message::Binary(Bytes::from_static(b"two")),
                        Message::Close(None),
                    ]
                )
            );
        });
    }

    #[test]
    fn sends_a_device_s_view_what_was_queued_ahead_of_its_close_as_the_daemon_stops() {
        runtime().block_on(async {
            let holds = crate::devices::Holds::default();
            let stop = CancellationToken::new();
            let hold = holds.hold("dev_1", &stop);
            let (ours, mine) = own_queue();
            let (outbox, inbox) = view::queue(MOST_UNSENT);
            outbox.send(b"one".to_vec()).unwrap();
            stop.cancel();
            holds.revoke("dev_1");
            ours.send(Own::Frame(Message::Close(None)));
            assert_eq!(
                written_to(mine, inbox, Some(hold.cut().clone())).await,
                (
                    Wrote::Closed,
                    vec![
                        Message::Binary(Bytes::from_static(b"one")),
                        Message::Close(None)
                    ]
                )
            );
        });
    }

    #[test]
    fn sends_a_revoked_device_s_view_nothing_queued_for_it_but_the_route_s_close() {
        runtime().block_on(async {
            let holds = crate::devices::Holds::default();
            let hold = holds.hold("dev_1", &CancellationToken::new());
            let (ours, mine) = own_queue();
            let (outbox, inbox) = view::queue(MOST_UNSENT);
            let writing =
                TaskTracker::new().spawn(written_to(mine, inbox, Some(hold.cut().clone())));
            holds.revoke("dev_1");
            outbox.send(b"output".to_vec()).unwrap();
            let taken = once(|| outbox.unsent(), |unsent| *unsent == 0).await == 0;
            outbox.notify(StreamServerFrame::SnapshotStart {
                history_lines: Some(3),
            });
            outbox.send(b"screen".to_vec()).unwrap();
            ours.send(Own::Pong);
            ours.send(Own::Ping);
            let close = Message::Close(Some(CloseFrame {
                code: close_code::POLICY,
                reason: "".into(),
            }));
            ours.send(Own::Frame(close.clone()));
            assert_eq!(
                (taken, writing.await.unwrap()),
                (true, (Wrote::Closed, vec![close]))
            );
        });
    }

    /// The views' hub, as far as what each view types and whether it says it is shown.
    #[derive(Default)]
    struct Typed {
        input: std::sync::Mutex<Vec<Vec<u8>>>,
        shown: std::sync::Mutex<Vec<bool>>,
    }

    impl Typed {
        fn typed(&self) -> Vec<Vec<u8>> {
            self.input.lock().unwrap().clone()
        }

        fn behind_the_route(self: &Arc<Self>) -> Streams {
            Streams {
                views: Arc::clone(self) as Arc<dyn Views>,
                ..Served::running().streams
            }
        }
    }

    impl Views for Typed {
        fn join(
            &self,
            _: TerminalId,
            _: Viewer,
            _: Size,
            _: Option<Resumes>,
        ) -> Answer<'static, Result<Attachment, JoinError>> {
            Box::pin(std::future::ready(Err(JoinError::Refused(
                "the view has joined".to_owned(),
            ))))
        }

        fn write(&self, _: &TerminalId, _: &AttachmentId, input: &[u8]) {
            self.input.lock().unwrap().push(input.to_vec());
        }

        fn engage(&self, _: &TerminalId, _: &AttachmentId) {}

        fn declare_epoch(&self, _: &TerminalId, _: &AttachmentId, _: u64) {}

        fn show(&self, _: &TerminalId, _: &AttachmentId, shown: bool) {
            self.shown.lock().unwrap().push(shown);
        }

        fn resize(&self, _: &TerminalId, _: &AttachmentId, _: Size) {}

        fn leave(&self, _: &TerminalId, _: &AttachmentId, _: LeaveReason) {}

        fn close(&self) {}
    }

    /// A view of `terminal()` that has said hello and is attached.
    fn view_past_its_hello<'a>(streams: &'a Streams, how: &'a How) -> View<'a> {
        let (own, _mine) = own_queue();
        let (outbox, inbox) = view::queue(MOST_UNSENT);
        View {
            streams,
            how,
            terminal: terminal().to_string(),
            own,
            outbox: Some(outbox),
            unsent: inbox.unsent(),
            said_hello: true,
            joining: None,
            leaving: Some(Leaving {
                views: Arc::clone(&streams.views),
                terminal: terminal(),
                id: AttachmentId::mint(1, [1; 16]),
                reason: LeaveReason::ClientClosed,
            }),
            closing: None,
        }
    }

    #[test]
    fn tells_the_hub_whether_a_view_is_shown_once_it_is_attached_and_not_before() {
        let typed = Arc::new(Typed::default());
        let streams = typed.behind_the_route();
        let how = quiet();
        let mut view = view_past_its_hello(&streams, &how);
        let attached = view.leaving.take();
        view.heard(Message::text(r#"{"type":"shown","shown":false}"#));
        let before = typed.shown.lock().unwrap().clone();
        view.leaving = attached;
        view.heard(Message::text(r#"{"type":"shown","shown":false}"#));
        view.heard(Message::text(r#"{"type":"shown","shown":true}"#));
        assert_eq!(
            (before, typed.shown.lock().unwrap().clone()),
            (vec![], vec![false, true])
        );
    }

    /// Read with nothing between: a frame held for more input, or for a timer, isn't typed yet.
    #[test]
    fn hands_a_lone_esc_to_the_hub_as_its_frame_is_heard_and_alone() {
        let typed = Arc::new(Typed::default());
        let streams = typed.behind_the_route();
        let how = quiet();
        let mut view = view_past_its_hello(&streams, &how);
        view.heard(Message::Binary(Bytes::from_static(b"\x1b")));
        let at_once = typed.typed();
        view.heard(Message::Binary(Bytes::from_static(b"x")));
        assert_eq!(
            (at_once, typed.typed()),
            (
                vec![b"\x1b".to_vec()],
                vec![b"\x1b".to_vec(), b"x".to_vec()]
            )
        );
    }

    /// What is typed of `waiting`, then of `later` once `then` was done, by a view that can't be
    /// sent to and whose socket stays open, and how long it was heard.
    fn typed_last(
        how: &How,
        waiting: impl IntoIterator<Item = Message>,
        then: impl FnOnce(),
        later: Option<Message>,
    ) -> (Vec<Vec<u8>>, Duration) {
        let typed = Arc::new(Typed::default());
        let streams = typed.behind_the_route();
        let mut view = view_past_its_hello(&streams, how);
        let took = paused().block_on(async {
            let later = futures_util::stream::once(async {
                tokio::time::sleep(LAST_WITHIN / 2).await;
                then();
                // As from another task: the reader is polled again before the frame is there.
                tokio::task::yield_now().await;
                later
            });
            let frames = futures_util::stream::iter(waiting)
                .chain(later.filter_map(std::future::ready))
                .map(Ok::<_, Infallible>)
                .chain(futures_util::stream::pending());
            let began = Instant::now();
            let _ = tokio::time::timeout(WAIT, hear_the_last(&mut view, pin!(frames))).await;
            began.elapsed()
        });
        (typed.typed(), took)
    }

    fn input() -> Message {
        Message::Binary(Bytes::from_static(b"ls\r"))
    }

    #[test]
    fn hears_no_more_than_1024_frames_or_1_mib_from_a_view_it_can_t_send_to() {
        let frames = |bytes: usize| {
            std::iter::repeat_with(move || Message::Binary(vec![b'x'; bytes].into())).take(3000)
        };
        assert_eq!(
            [1, 1 << 18, 1 << 20]
                .map(|bytes| { typed_last(&quiet(), frames(bytes), || (), None).0.len() }),
            [1024, 4, 1]
        );
    }

    #[test]
    fn hears_a_view_it_can_t_send_to_for_1_s_where_its_socket_stays_open() {
        assert_eq!(
            typed_last(&quiet(), [], || (), Some(input())),
            (vec![b"ls\r".to_vec()], Duration::from_secs(1))
        );
    }

    #[test]
    fn hears_nothing_more_from_a_revoked_device_s_view_it_can_t_send_to() {
        let holds = crate::devices::Holds::default();
        let hold = holds.hold("dev_1", &CancellationToken::new());
        let how = How {
            device: Some(hold.cut().clone()),
            ..quiet()
        };
        let revoked_meanwhile =
            typed_last(&how, [input()], || holds.revoke("dev_1"), Some(input()));
        assert_eq!(
            [
                revoked_meanwhile.0,
                typed_last(&how, [input()], || (), None).0
            ],
            [vec![b"ls\r".to_vec()], vec![]]
        );
    }

    #[test]
    fn hears_nothing_more_from_a_view_it_can_t_send_to_once_the_daemon_stops() {
        let how = quiet();
        let typed = typed_last(&how, [input()], || how.stop.cancel(), Some(input())).0;
        assert_eq!(typed, [b"ls\r"]);
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn reads_the_socket_after_its_close_until_the_client_closes_too() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            let how = quiet();
            let stop = how.stop.clone();
            let mut client = served.open_answering(terminal().as_str(), how, false);
            client.attached("observe").await;
            stop.cancel();
            let (_, heard) = client.until_closed().await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            let read_on = !client.says.is_closed();
            client.send(Message::Close(None));
            assert_eq!(
                (heard.code(), read_on, served.ended().await),
                (Some(close_code::AWAY), true, true)
            );
        });
    }

    // Sandbox-only by name alone: it serves a view through serve, whose closes of the socket the
    // signal scan can't tell from a holder stream's close; over the fake runtime it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn ends_a_view_still_joining_as_timed_out_once_its_client_stops_answering() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let served = Served::running();
            // The first view takes the snapshot made as the stream opened; the next asks for one.
            let mut first = served.open(terminal().as_str(), quiet());
            first.attached("observe").await;
            served.fake.hold_snapshots();
            let client = served.open(terminal().as_str(), how(Duration::from_millis(300)));
            client.say(&hello(BUILD, "observe"));
            let ends = once(|| served.ends(), |ends| !ends.is_empty()).await;
            let reasons: Vec<String> = ends
                .iter()
                .filter_map(|end| end.rsplit(' ').next().map(str::to_owned))
                .collect();
            assert_eq!(reasons, vec!["timed_out".to_owned()]);
        });
    }
}
