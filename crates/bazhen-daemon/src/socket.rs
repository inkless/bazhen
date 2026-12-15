//! What the daemon's WebSocket streams share: the queue a stream's writer sends from, counted in
//! text frames and their bytes; the writer; the close handshake; and how a paired device's stream
//! ends once the device is cut.

use std::collections::VecDeque;
use std::pin::{Pin, pin};
use std::sync::{Mutex as StdMutex, MutexGuard, PoisonError};

use axum::extract::ws::{CloseFrame, Message, close_code};
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::devices::Cut;

/// What a stream queues for its writer: a frame, and what the stream is told once it is sent.
pub(crate) trait Queued {
    type Sent;
    fn message(&self) -> &Message;
    fn into_parts(self) -> (Message, Self::Sent);
}

/// The text frames queued for a peer and not yet sent, and their bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Unsent {
    pub(crate) frames: usize,
    pub(crate) bytes: usize,
}

impl Unsent {
    /// What `message` adds: a text frame and its bytes; nothing for any other.
    fn of(message: &Message) -> Self {
        match message {
            Message::Text(text) => Self {
                frames: 1,
                bytes: text.len(),
            },
            _ => Self::default(),
        }
    }

    fn add(&mut self, more: Self) {
        self.frames += more.frames;
        self.bytes += more.bytes;
    }

    fn take(&mut self, less: Self) {
        self.frames = self.frames.saturating_sub(less.frames);
        self.bytes = self.bytes.saturating_sub(less.bytes);
    }
}

/// The frames a stream has queued for its writer, in order, and what of them is still unsent:
/// one the writer has taken counts until it is sent.
pub(crate) struct Outbox<Q> {
    queue: StdMutex<Queue<Q>>,
    more: Notify,
}

struct Queue<Q> {
    frames: VecDeque<Q>,
    unsent: Unsent,
    ended: bool,
}

/// The queue by its counts alone: its frames carry what the peer is sent.
impl<Q> std::fmt::Debug for Outbox<Q> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let queue = self.queue();
        f.debug_struct("Outbox")
            .field("queued", &queue.frames.len())
            .field("unsent", &queue.unsent)
            .field("ended", &queue.ended)
            .finish()
    }
}

impl<Q> Default for Outbox<Q> {
    fn default() -> Self {
        Self {
            queue: StdMutex::new(Queue {
                frames: VecDeque::new(),
                unsent: Unsent::default(),
                ended: false,
            }),
            more: Notify::new(),
        }
    }
}

impl<Q> Outbox<Q> {
    fn queue(&self) -> MutexGuard<'_, Queue<Q>> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<Q: Queued> Outbox<Q> {
    /// Queues `frame` behind the others. Once the stream has ended, the writer sends what is
    /// already queued and nothing after it.
    pub(crate) fn send(&self, frame: Q) {
        let mut queue = self.queue();
        if queue.ended {
            return;
        }
        queue.unsent.add(Unsent::of(frame.message()));
        queue.frames.push_back(frame);
        drop(queue);
        self.more.notify_one();
    }

    /// Drops each queued frame `keep` doesn't keep, which counts no longer; returns how many.
    pub(crate) fn retain(&self, mut keep: impl FnMut(&Q) -> bool) -> usize {
        let mut queue = self.queue();
        let Queue { frames, unsent, .. } = &mut *queue;
        let before = frames.len();
        frames.retain(|frame| {
            let kept = keep(frame);
            if !kept {
                unsent.take(Unsent::of(frame.message()));
            }
            kept
        });
        before - frames.len()
    }

    pub(crate) fn unsent(&self) -> Unsent {
        self.queue().unsent
    }

    /// Every frame queued, as though the writer sent them all.
    #[cfg(test)]
    pub(crate) fn drain(&self) -> Vec<Q> {
        let mut queue = self.queue();
        queue.unsent = Unsent::default();
        queue.frames.drain(..).collect()
    }

    /// The stream has ended: the writer ends once what is queued is sent.
    pub(crate) fn end(&self) {
        self.queue().ended = true;
        self.more.notify_one();
    }

    /// The next frame to send, once there is one; none once the stream has ended and every frame
    /// is taken.
    async fn next(&self) -> Option<Q> {
        loop {
            {
                let mut queue = self.queue();
                if let Some(frame) = queue.frames.pop_front() {
                    return Some(frame);
                }
                if queue.ended {
                    return None;
                }
            }
            // A frame queued since the look above left a permit, so this wakes at once.
            self.more.notified().await;
        }
    }

    /// A frame the writer took, which counted as `counted`, is sent or dropped: it counts no
    /// longer. Returns what is still unsent.
    fn sent_counted(&self, counted: Unsent) -> Unsent {
        let mut queue = self.queue();
        queue.unsent.take(counted);
        queue.unsent
    }
}

/// Sends what `outbox` queues, in order, telling `sent` of each frame sent with what is still
/// unsent, then flushes `sink`, which sends the answer the socket queued to a client's close.
/// Once `device` is cut, it sends nothing more but the close.
pub(crate) async fn write<Q: Queued>(
    sink: impl Sink<Message>,
    outbox: &Outbox<Q>,
    device: Option<Cut>,
    mut sent: impl FnMut(Q::Sent, Unsent),
) {
    let mut sink = pin!(sink);
    while let Some(frame) = outbox.next().await {
        let (message, after) = frame.into_parts();
        let counted = Unsent::of(&message);
        let closing = matches!(message, Message::Close(_));
        if !closing && device.as_ref().is_some_and(Cut::is_cut) {
            outbox.sent_counted(counted);
            continue;
        }
        let result = sink.send(message).await;
        let unsent = outbox.sent_counted(counted);
        // Even a send that failed leaves the reply to a client's close queued, for the flush.
        if result.is_err() || closing {
            break;
        }
        sent(after, unsent);
    }
    let _ = sink.flush().await;
}

/// How a stream ended: with a close of the daemon's own queued, with a client's close to answer,
/// or with no one to say anything to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Ending {
    Closing,
    Answering,
    Gone,
}

/// Ends a stream as `ending` says: sends what is queued, then for a close of the daemon's own,
/// reads the client until it closes too, goes, or `by` comes.
pub(crate) async fn end<E>(
    ending: Ending,
    heard: Pin<&mut impl Stream<Item = Result<Message, E>>>,
    writing: Pin<&mut impl Future<Output = ()>>,
    by: Instant,
) {
    match ending {
        Ending::Closing => close_by(heard, writing, by).await,
        Ending::Answering => {
            let _ = tokio::time::timeout_at(by, writing).await;
        }
        Ending::Gone => {}
    }
}

/// Sends what is queued and the daemon's close, reading what the client still sends meanwhile,
/// until the client closes too, goes, or `by` comes: dropped at once, unread input would reset the
/// connection under the close.
async fn close_by<E>(
    mut heard: Pin<&mut impl Stream<Item = Result<Message, E>>>,
    mut writing: Pin<&mut impl Future<Output = ()>>,
    by: Instant,
) {
    let (mut written, mut peer_closed) = (false, false);
    loop {
        tokio::select! {
            biased;
            () = &mut writing, if !written => {
                if peer_closed {
                    return;
                }
                written = true;
            }
            () = tokio::time::sleep_until(by) => return,
            // A client that closed first is answered by the writer's flush, so it is heard no more.
            message = heard.next(), if !peer_closed => match message {
                None | Some(Err(_)) => return,
                Some(Ok(Message::Close(_))) if written => return,
                Some(Ok(Message::Close(_))) => peer_closed = true,
                Some(Ok(_)) => {}
            },
        }
    }
}

pub(crate) fn closing(code: u16, reason: &'static str) -> Message {
    Message::Close(Some(CloseFrame {
        code,
        reason: reason.into(),
    }))
}

/// Whether `device` is a paired device's that has been cut or has ended with the daemon.
pub(crate) fn device_ended(device: Option<&Cut>) -> bool {
    device.is_some_and(Cut::has_ended)
}

/// The close a stream is sent as the daemon stops or its device's stream ends: the device's if it
/// was cut, though the daemon stops too.
pub(crate) fn device_close(device: Option<&Cut>) -> u16 {
    device.map_or(close_code::AWAY, Cut::close_code)
}

/// Resolves once `device` has ended, and never for a stream that isn't a device's.
pub(crate) async fn ended(device: Option<&Cut>) {
    match device {
        Some(device) => device.ended().await,
        None => std::future::pending().await,
    }
}
