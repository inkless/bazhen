//! `/v1/events`: the log from a client's cursor, the backlog then each new event, every one once.

use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use bazhen_protocol::events::{ClientEventFrame, EventFrame, EventStreamQuery, ResetReason};
use bazhen_store::{FrameError, Kinds, Page, Reads};
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use tokio::sync::{Notify, mpsc};
use tokio::time::{Instant, MissedTickBehavior};
use tokio_util::sync::CancellationToken;

use crate::accept::Held;
use crate::devices::Cut;
use crate::heartbeat::{Beat, Heartbeat, Pulse};
use crate::writer::Writer;

/// How many events a page holds.
pub(crate) const PAGE: u32 = 500;

/// Where a stream resumes: after event `after` of the log whose epoch is `epoch`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub(crate) epoch: String,
    pub(crate) after: u64,
}

/// The cursor a stream's query names, as `EventStreamQuery` reads it.
pub(crate) fn cursor(query: &[(String, String)]) -> Option<Cursor> {
    let EventStreamQuery { epoch, after } = EventStreamQuery::parse(query)?;
    Some(Cursor {
        epoch,
        // `Number()` reads one past every id as larger than any, so the cursor is foreign.
        after: after.parse().unwrap_or(u64::MAX),
    })
}

/// What a feed does next.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// The cursor can't resume: send `reset` and close.
    Reset(ResetReason),
    /// Send these frames, then say when the last is written.
    Send(Vec<String>),
    /// Nothing until a commit, or until the page in flight is written.
    Wait,
}

/// Why a feed stopped on the daemon's side.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Broke {
    #[error(transparent)]
    Read(#[from] rusqlite::Error),
    #[error(transparent)]
    Frame(#[from] FrameError),
}

/// One subscriber's place in the log. One page is in flight at a time, so a slow client falls
/// behind in the store rather than in memory, and the cursor is checked before every page, since
/// retention can overtake a client still reading an old backlog.
#[derive(Debug)]
pub(crate) struct Feed {
    cursor: Cursor,
    page: u32,
    in_flight: bool,
    /// The event types the store's events may have, the core's and its layers'.
    kinds: Arc<Kinds>,
}

impl Feed {
    pub(crate) fn new(cursor: Cursor, page: u32, kinds: Arc<Kinds>) -> Self {
        Self {
            cursor,
            page,
            in_flight: false,
            kinds,
        }
    }

    /// The next page from the cursor. A page holding an event that can't be framed fails before
    /// the cursor moves past it.
    ///
    /// # Errors
    ///
    /// [`Broke`]: the log can't be read, or an event in the page can't be framed.
    pub(crate) fn next(&mut self, reads: Reads<'_>) -> Result<Next, Broke> {
        if self.in_flight {
            return Ok(Next::Wait);
        }
        match reads.page(&self.cursor.epoch, self.cursor.after, self.page)? {
            Page::Reset(reason) => Ok(Next::Reset(reason)),
            Page::Events(events) => {
                let Some(last) = events.last() else {
                    return Ok(Next::Wait);
                };
                let frames = events
                    .iter()
                    .map(|event| event.frame(&self.kinds))
                    .collect::<Result<_, _>>()?;
                self.cursor.after = last.id;
                self.in_flight = true;
                Ok(Next::Send(frames))
            }
        }
    }

    /// The page in flight has been written.
    pub(crate) fn written(&mut self) {
        self.in_flight = false;
    }
}

/// What a stream needs of the daemon.
#[derive(Debug, Clone)]
pub(crate) struct Streaming {
    pub(crate) store: Writer,
    pub(crate) stop: CancellationToken,
    /// For a paired device's stream, how it ends: cut once the device is revoked or lapses.
    pub(crate) device: Option<Cut>,
    pub(crate) heartbeat: Heartbeat,
    /// Which pages are in sight, as each stream's says.
    pub(crate) presence: Arc<crate::presence::Presence>,
}

/// Whether the stream is a device's that has been cut or has ended with the daemon.
fn device_ended(how: &Streaming) -> bool {
    how.device.as_ref().is_some_and(Cut::has_ended)
}

/// The close a stream is sent as the daemon stops or its device's stream ends: the device's if it
/// was cut, though the daemon stops too.
fn device_close(how: &Streaming) -> u16 {
    how.device
        .as_ref()
        .map_or(close_code::AWAY, Cut::close_code)
}

/// Resolves once `device` has ended, and never for a stream that isn't a device's.
async fn ended(device: Option<&Cut>) {
    match device {
        Some(device) => device.ended().await,
        None => std::future::pending().await,
    }
}

/// A frame for the writer, and whether it ends a page.
struct Out {
    message: Message,
    ends_page: bool,
}

/// A frame by its kind and length alone: it carries an event's payload, which may hold a brief, a
/// note or mail. The check on derived Debug doesn't read a field named `message`, so it can't see
/// this one.
impl std::fmt::Debug for Out {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (kind, len) = match &self.message {
            Message::Text(text) => ("Text", text.len()),
            Message::Binary(bytes) => ("Binary", bytes.len()),
            Message::Ping(bytes) => ("Ping", bytes.len()),
            Message::Pong(bytes) => ("Pong", bytes.len()),
            Message::Close(frame) => ("Close", frame.as_ref().map_or(0, |c| c.reason.len())),
        };
        f.debug_struct("Out")
            .field("message", &format_args!("{kind}({len})"))
            .field("ends_page", &self.ends_page)
            .finish()
    }
}

/// How a stream ended: with a close of the daemon's own queued, with a client's close to answer,
/// or with no one to say anything to.
#[derive(Debug, PartialEq, Eq)]
enum Ending {
    Closing,
    Answering,
    Gone,
}

/// Streams the log on `socket` from `cursor` until the client goes, the cursor can't resume, or
/// the daemon stops. `held` keeps the connection's place under its listener's cap and drain.
pub(crate) async fn stream(socket: WebSocket, cursor: Cursor, how: Streaming, held: Option<Held>) {
    let (sink, heard) = socket.split();
    over(sink, heard, cursor, how, held).await;
}

/// [`stream`], sending on `sink` what the client is sent and hearing from `heard` what it sends.
async fn over<E>(
    sink: impl Sink<Message>,
    heard: impl Stream<Item = Result<Message, E>>,
    cursor: Cursor,
    how: Streaming,
    held: Option<Held>,
) {
    // First, so however the stream ends, its page stops counting as in sight.
    let view = how.presence.view();
    let _held = held;
    let (out, queued) = mpsc::unbounded_channel();
    let unsent = Arc::new(AtomicUsize::new(0));
    let written = Arc::new(Notify::new());
    let mut writing = pin!(write(
        sink,
        queued,
        Arc::clone(&unsent),
        Arc::clone(&written),
        how.device.clone(),
    ));
    let mut heard = pin!(heard);
    let ending = tokio::select! {
        ending = follow(heard.as_mut(), &out, cursor, &how, &unsent, &written, &view) => ending,
        () = &mut writing => return,
    };
    drop(out);
    let by = Instant::now() + how.heartbeat.close_within();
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

/// Sends what is queued, in order, saying when each page's last frame is written, then flushes
/// `sink`, which sends the answer the socket queued to a client's close. Once `device` is cut, it
/// sends nothing more but the close.
async fn write(
    sink: impl Sink<Message>,
    mut queued: mpsc::UnboundedReceiver<Out>,
    unsent: Arc<AtomicUsize>,
    written: Arc<Notify>,
    device: Option<Cut>,
) {
    let mut sink = pin!(sink);
    while let Some(Out { message, ends_page }) = queued.recv().await {
        let counted = matches!(message, Message::Text(_));
        let closing = matches!(message, Message::Close(_));
        if !closing && device.as_ref().is_some_and(Cut::is_cut) {
            if counted {
                unsent.fetch_sub(1, Ordering::Relaxed);
            }
            continue;
        }
        let sent = sink.send(message).await;
        if counted {
            unsent.fetch_sub(1, Ordering::Relaxed);
        }
        // Even a send that failed leaves the reply to a client's close queued, for the flush.
        if sent.is_err() || closing {
            break;
        }
        if ends_page {
            written.notify_one();
        }
    }
    let _ = sink.flush().await;
}

fn closing(code: u16, reason: &'static str) -> Message {
    Message::Close(Some(CloseFrame {
        code,
        reason: reason.into(),
    }))
}

/// What the client said in `message`: whether its page is in sight. A frame this build doesn't
/// know is skipped, as clients skip unknown events.
fn said(message: &Message, view: &crate::presence::View) {
    if let Message::Text(text) = message
        && let Ok(ClientEventFrame::Visibility { visible }) =
            serde_json::from_str::<ClientEventFrame>(text)
    {
        view.report(visible, Instant::now());
    }
}

/// Feeds the log to the writer and listens to the client, until the stream ends.
async fn follow<E>(
    mut heard: Pin<&mut impl Stream<Item = Result<Message, E>>>,
    out: &mpsc::UnboundedSender<Out>,
    cursor: Cursor,
    how: &Streaming,
    unsent: &AtomicUsize,
    written: &Notify,
    view: &crate::presence::View,
) -> Ending {
    let send = |message: Message, ends_page: bool| {
        if matches!(message, Message::Text(_)) {
            unsent.fetch_add(1, Ordering::Relaxed);
        }
        // The writer ends only once this stream has, so nothing sent here is lost.
        let _ = out.send(Out { message, ends_page });
    };
    let failed = |err: &dyn std::fmt::Display| {
        tracing::error!("an event stream failed: {err}");
        send(closing(close_code::ERROR, "internal error"), false);
        Ending::Closing
    };
    let mut reader = match how.store.reader() {
        Ok(reader) => reader,
        Err(err) => return failed(&err),
    };
    let mut feed = Feed::new(cursor, PAGE, how.store.kinds());
    let mut committed = how.store.committed();
    // The first read below takes in every commit so far; only one after it calls for another.
    committed.mark_unchanged();
    let mut pulse = Pulse::new(how.heartbeat.patience);
    let every = how.heartbeat.every;
    let mut beat = tokio::time::interval_at(Instant::now() + every, every);
    // A stall doesn't fire the beats it missed back to back, a ping then at once its verdict, which
    // would find a peer gone that had no turn to answer; the next beat is a whole beat on.
    beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut pump = true;
    loop {
        if pump {
            pump = false;
            let read = tokio::task::spawn_blocking(move || {
                let next = feed.next(reader.reads());
                (reader, feed, next)
            })
            .await;
            let next = match read {
                Ok((kept, moved, next)) => {
                    (reader, feed) = (kept, moved);
                    next
                }
                Err(lost) => return failed(&lost),
            };
            // A device revoked or lapsed before its stream opened, or while it was read, is
            // sent none of it.
            if device_ended(how) {
                send(closing(device_close(how), ""), false);
                return Ending::Closing;
            }
            match next {
                Ok(Next::Wait) => {}
                Ok(Next::Send(frames)) => {
                    let last = frames.len().saturating_sub(1);
                    for (i, frame) in frames.into_iter().enumerate() {
                        send(Message::Text(frame.into()), i == last);
                    }
                }
                Ok(Next::Reset(reason)) => {
                    match serde_json::to_string(&EventFrame::Reset { reason }) {
                        Ok(reset) => send(Message::Text(reset.into()), false),
                        Err(err) => return failed(&err),
                    }
                    send(Message::Close(None), false);
                    return Ending::Closing;
                }
                Err(err) => return failed(&err),
            }
        }
        tokio::select! {
            () = how.stop.cancelled() => {
                send(closing(device_close(how), ""), false);
                return Ending::Closing;
            }
            () = ended(how.device.as_ref()) => {
                send(closing(device_close(how), ""), false);
                return Ending::Closing;
            }
            message = heard.next() => match message {
                None | Some(Err(_)) => return Ending::Gone,
                Some(Ok(Message::Close(_))) => return Ending::Answering,
                Some(Ok(message)) => {
                    pulse.heard();
                    said(&message, view);
                }
            },
            _ = beat.tick() => match pulse.beat(unsent.load(Ordering::Relaxed)) {
                Beat::Ping => send(Message::Ping(Bytes::new()), false),
                Beat::Gone => return Ending::Gone,
            },
            changed = committed.changed() => {
                if changed.is_err() {
                    send(closing(close_code::AWAY, ""), false);
                    return Ending::Closing;
                }
                pump = true;
            }
            () = written.notified() => {
                feed.written();
                pump = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::redaction::hides_the_secret;
    use bazhen_protocol::events::TaskCreated;
    use bazhen_protocol::ids::TaskId;
    use bazhen_protocol::nullable::Nullable;
    use bazhen_store::{NewEvent, Store};

    use bazhen_protocol::events::EVENT_FRAME_MAX_BYTES;

    use tokio_util::task::TaskTracker;

    use super::*;
    use crate::testing::{TempDir, paused};

    fn pairs(query: &[(&str, &str)]) -> Vec<(String, String)> {
        query
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn takes_a_cursor_whole_though_it_names_no_version_and_refuses_one_that_isnt() {
        let at = |epoch: &str, after| {
            Some(Cursor {
                epoch: epoch.to_owned(),
                after,
            })
        };
        assert_eq!(
            [
                cursor(&pairs(&[("epoch", "e"), ("after", "7")])),
                cursor(&pairs(&[
                    ("epoch", "e"),
                    ("after", "1"),
                    ("after", "2"),
                    ("v", "9")
                ])),
                cursor(&pairs(&[("epoch", "e"), ("after", "99999999999999999999")])),
                cursor(&pairs(&[("epoch", ""), ("after", "1")])),
                cursor(&pairs(&[("epoch", "e"), ("after", "-1")])),
                cursor(&pairs(&[("epoch", "e"), ("after", "")])),
                cursor(&pairs(&[("epoch", "e"), ("after", "\u{0661}")])),
                cursor(&pairs(&[("after", "1")])),
            ],
            [
                at("e", 7),
                at("e", 2),
                at("e", u64::MAX),
                None,
                None,
                None,
                None,
                None
            ]
        );
    }

    fn created(n: u8) -> NewEvent {
        NewEvent::TaskCreated {
            task: TaskId::mint(1, [n; 16]),
            actor: "human".to_owned(),
            payload: TaskCreated {
                title: format!("Task {n}"),
                brief: "b".to_owned(),
                owner_agent_id: None,
                parent_task_id: None,
                delegated_from: Nullable::Null,
            },
        }
    }

    fn append(store: &mut Store, n: u8) -> u64 {
        store.write(|w| w.append(&created(n))).unwrap()
    }

    fn ids(next: &Next) -> Vec<u64> {
        let Next::Send(frames) = next else {
            return Vec::new();
        };
        frames
            .iter()
            .map(|f| {
                let frame: serde_json::Value = serde_json::from_str(f).unwrap();
                frame["event"]["id"].as_u64().unwrap()
            })
            .collect()
    }

    fn opened(dir: &TempDir) -> (Store, Feed) {
        let store = Store::open(&dir.path().join("bazhen.db")).unwrap();
        let epoch = store.reads().epoch().unwrap();
        let kinds = store.kinds();
        (store, Feed::new(Cursor { epoch, after: 0 }, 2, kinds))
    }

    #[test]
    fn sends_the_backlog_after_the_cursor_then_each_new_event_every_one_once() {
        let dir = TempDir::new("feed-order");
        let (mut store, mut feed) = opened(&dir);
        let backlog: Vec<u64> = (1..=3).map(|n| append(&mut store, n)).collect();
        let mut sent = Vec::new();
        for _ in 0..3 {
            sent.extend(ids(&feed.next(store.reads()).unwrap()));
            feed.written();
        }
        assert_eq!(sent, backlog);
        let later = append(&mut store, 4);
        assert_eq!(ids(&feed.next(store.reads()).unwrap()), [later]);
        feed.written();
        assert_eq!(feed.next(store.reads()).unwrap(), Next::Wait);
    }

    #[test]
    fn keeps_one_page_in_flight_and_reads_what_arrived_meanwhile_once_it_is_written() {
        let dir = TempDir::new("feed-in-flight");
        let (mut store, mut feed) = opened(&dir);
        let first = append(&mut store, 1);
        assert_eq!(ids(&feed.next(store.reads()).unwrap()), [first]);
        let meanwhile = [append(&mut store, 2), append(&mut store, 3)];
        assert_eq!(feed.next(store.reads()).unwrap(), Next::Wait);
        feed.written();
        assert_eq!(ids(&feed.next(store.reads()).unwrap()), meanwhile);
    }

    #[test]
    fn resets_a_client_that_retention_overtakes_while_it_reads_an_old_backlog() {
        let dir = TempDir::new("feed-stale");
        let (mut store, mut feed) = opened(&dir);
        let path = dir.path().join("bazhen.db");
        let visit = "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
             VALUES ((SELECT id FROM host), '2000-01-01T00:00:00.000Z', 'attachment.ended',
               'attachment', 'att_1', 'system', '{\"reason\":\"client_closed\"}')";
        let db = rusqlite::Connection::open(&path).unwrap();
        for _ in 0..5 {
            db.execute(visit, ()).unwrap();
        }
        assert_eq!(ids(&feed.next(store.reads()).unwrap()), [1, 2]);
        feed.written();
        store
            .prune_batch(
                "2020-01-01T00:00:00Z".parse().unwrap(),
                std::num::NonZeroU32::new(1000).unwrap(),
            )
            .unwrap();
        assert_eq!(
            feed.next(store.reads()).unwrap(),
            Next::Reset(ResetReason::Stale)
        );
    }

    #[test]
    fn resets_a_cursor_from_another_store_at_once_sending_it_no_events() {
        let dir = TempDir::new("feed-foreign");
        let (mut store, _) = opened(&dir);
        append(&mut store, 1);
        let mut feed = Feed::new(
            Cursor {
                epoch: "0".repeat(32),
                after: 0,
            },
            2,
            store.kinds(),
        );
        assert_eq!(
            feed.next(store.reads()).unwrap(),
            Next::Reset(ResetReason::Foreign)
        );
    }

    /// The socket's routes on loopback TCP, over a store of their own.
    struct Daemon {
        address: std::net::SocketAddr,
        stop: crate::routes::Stop,
        store: Writer,
        thread: Option<crate::writer::Thread>,
        runtime: tokio::runtime::Runtime,
        dir: TempDir,
    }

    impl Daemon {
        fn start(name: &str) -> Self {
            let dir = TempDir::new(name);
            let path = dir.path().join("bazhen.db");
            let (store, thread) = crate::writer::start(Store::open(&path).unwrap(), &path).unwrap();
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap();
            let stop = crate::routes::Stop::default();
            let shared = crate::routes::Shared::new("f", stop.clone(), store.clone());
            let listener = runtime
                .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
                .unwrap();
            let address = listener.local_addr().unwrap();
            runtime.spawn(crate::accept::serve_on(
                listener,
                crate::testing::without_the_callers_socket(crate::routes::socket_router(shared)),
                crate::accept::SOCKET,
                stop.token().clone(),
                tokio_util::task::TaskTracker::new(),
                || {},
            ));
            Self {
                address,
                stop,
                store,
                thread: Some(thread),
                runtime,
                dir,
            }
        }

        fn append(&self, n: u8) -> u64 {
            self.runtime
                .block_on(
                    self.store
                        .run(move |store| store.write(|w| w.append(&created(n)))),
                )
                .unwrap()
                .unwrap()
        }

        fn epoch(&self) -> String {
            self.store.reader().unwrap().reads().epoch().unwrap()
        }

        fn open(&self, query: &str) -> Result<Client, tungstenite::Error> {
            let tcp = std::net::TcpStream::connect(self.address).unwrap();
            tcp.set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let url = format!("ws://{}/v1/events?{query}", self.address);
            tungstenite::client(url, tcp)
                .map(|(ws, _)| ws)
                .map_err(|err| match err {
                    tungstenite::HandshakeError::Failure(err) => err,
                    tungstenite::HandshakeError::Interrupted(_) => panic!("interrupted"),
                })
        }

        fn follow(&self, after: u64) -> Client {
            self.open(&format!("epoch={}&after={after}", self.epoch()))
                .unwrap()
        }
    }

    impl Drop for Daemon {
        fn drop(&mut self) {
            self.stop.now(crate::routes::Reason::Requested);
            if let Some(thread) = self.thread.take() {
                thread.finish();
            }
        }
    }

    type Client = tungstenite::WebSocket<std::net::TcpStream>;

    /// The next frame the daemon sends that isn't a ping, a text frame as JSON and a close as its
    /// code and reason; `None` once the connection has ended without one. Pings don't put off
    /// the five seconds it waits.
    fn heard(ws: &mut Client) -> Option<serde_json::Value> {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            assert!(std::time::Instant::now() < until, "nothing heard");
            match ws.read() {
                Ok(tungstenite::Message::Text(text)) => {
                    return Some(serde_json::from_str(&text).unwrap());
                }
                Ok(tungstenite::Message::Close(frame)) => {
                    let frame = frame.unwrap_or_else(|| tungstenite::protocol::CloseFrame {
                        code: tungstenite::protocol::frame::coding::CloseCode::Status,
                        reason: "".into(),
                    });
                    return Some(serde_json::json!({
                        "close": u16::from(frame.code),
                        "reason": frame.reason.as_str(),
                    }));
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(err))
                    if err.kind() == std::io::ErrorKind::WouldBlock
                        || err.kind() == std::io::ErrorKind::TimedOut =>
                {
                    panic!("nothing heard: {err}")
                }
                Err(_) => return None,
            }
        }
    }

    fn event_id(frame: Option<serde_json::Value>) -> u64 {
        let frame = frame.unwrap();
        assert_eq!(frame["type"], "event", "{frame}");
        frame["event"]["id"].as_u64().unwrap()
    }

    #[test]
    fn streams_the_events_after_the_cursor_it_was_opened_with_then_each_new_one() {
        let daemon = Daemon::start("stream-order");
        let ids: Vec<u64> = (1..=3).map(|n| daemon.append(n)).collect();
        let mut ws = daemon.follow(ids[0]);
        assert_eq!(
            [event_id(heard(&mut ws)), event_id(heard(&mut ws))],
            [ids[1], ids[2]]
        );
        let later = daemon.append(4);
        assert_eq!(event_id(heard(&mut ws)), later);
    }

    #[test]
    fn resets_a_cursor_from_another_store_and_closes() {
        let daemon = Daemon::start("stream-foreign");
        daemon.append(1);
        let mut ws = daemon
            .open(&format!("epoch={}&after=0", "0".repeat(32)))
            .unwrap();
        assert_eq!(
            [heard(&mut ws), heard(&mut ws)],
            [
                Some(serde_json::json!({"type": "reset", "reason": "foreign"})),
                Some(serde_json::json!({"close": 1005, "reason": ""})),
            ]
        );
    }

    #[test]
    fn refuses_an_upgrade_whose_cursor_isnt_whole_with_400() {
        let daemon = Daemon::start("stream-refused");
        for query in ["after=0", "epoch=e&after=x", "epoch=e"] {
            match daemon.open(query) {
                Err(tungstenite::Error::Http(answer)) => assert_eq!(
                    (
                        answer.status().as_u16(),
                        answer
                            .headers()
                            .get("connection")
                            .map(|v| v.to_str().unwrap()),
                        answer.body().as_deref().map_or(0, <[u8]>::len),
                    ),
                    (400, Some("close"), 0),
                    "{query}"
                ),
                other => panic!("{query}: {other:?}"),
            }
        }
    }

    #[test]
    fn closes_with_1011_a_stream_whose_page_wont_frame() {
        let daemon = Daemon::start("stream-broken");
        rusqlite::Connection::open(daemon.dir.path().join("bazhen.db"))
            .unwrap()
            .execute(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                 VALUES ((SELECT id FROM host), '2026-11-01T00:00:00.000Z', 'task.created',
                   'task', 't', 'system', '\"brief\"')",
                (),
            )
            .unwrap();
        let mut ws = daemon.follow(0);
        assert_eq!(
            heard(&mut ws),
            Some(serde_json::json!({"close": 1011, "reason": "internal error"}))
        );
    }

    #[test]
    fn closes_going_away_when_the_daemon_stops() {
        let daemon = Daemon::start("stream-stop");
        let mut ws = daemon.follow(0);
        daemon.stop.now(crate::routes::Reason::Requested);
        assert_eq!(
            heard(&mut ws),
            Some(serde_json::json!({"close": 1001, "reason": ""}))
        );
    }

    #[test]
    fn sends_its_close_whole_to_a_client_that_sent_on_after_the_close_began() {
        let daemon = Daemon::start("stream-close-unread");
        // A page far larger than the client's receive buffer, so the close waits behind it in the
        // daemon's send queue.
        let db = rusqlite::Connection::open(daemon.dir.path().join("bazhen.db")).unwrap();
        db.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200)
             INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
             SELECT (SELECT id FROM host), '2026-11-01T00:00:00.000Z', 'attachment.ended',
               'attachment', 'att_' || hex(zeroblob(20000)), 'system',
               '{\"reason\":\"client_closed\"}'
             FROM n",
            (),
        )
        .unwrap();
        let mut ws = daemon.follow(0);
        // Left to grow, loopback's receive buffer could take the whole page, and the close with it.
        rustix::net::sockopt::set_socket_recv_buffer_size(ws.get_ref(), 1 << 16).unwrap();
        daemon.stop.now(crate::routes::Reason::Requested);
        // It reports with each event it reads, so most of what it says comes once the stream has
        // stopped reading it to close.
        let report = r#"{"type":"visibility","visible":true}"#;
        let last = loop {
            match heard(&mut ws) {
                Some(frame) if frame["type"] == "event" => {
                    let _ = ws.send(tungstenite::Message::text(report));
                }
                other => break other,
            }
        };
        assert_eq!(last, Some(serde_json::json!({"close": 1001, "reason": ""})));
    }

    #[test]
    fn answers_a_client_that_closes_with_a_close_of_its_own() {
        let daemon = Daemon::start("stream-client-close");
        let mut ws = daemon.follow(0);
        ws.send(tungstenite::Message::Close(None)).unwrap();
        let ended = loop {
            match ws.read() {
                Ok(_) => {}
                Err(err) => break err,
            }
        };
        assert!(
            matches!(ended, tungstenite::Error::ConnectionClosed),
            "{ended}"
        );
    }

    #[test]
    fn answers_a_client_that_closes_while_a_page_is_still_queued_for_it() {
        let daemon = Daemon::start("stream-close-mid-page");
        for n in 1..=200 {
            daemon.append(n);
        }
        let mut ws = daemon.follow(0);
        ws.send(tungstenite::Message::Close(None)).unwrap();
        let ended = loop {
            match ws.read() {
                Ok(_) => {}
                Err(err) => break err,
            }
        };
        assert!(
            matches!(ended, tungstenite::Error::ConnectionClosed),
            "{ended}"
        );
    }

    /// Beating every 200 ms of a paused clock, patient for three beats.
    const BEAT: Heartbeat = Heartbeat {
        every: std::time::Duration::from_millis(200),
        patience: 3,
    };

    /// A stream to a client in this process, on a paused clock: what the client gets, what it
    /// says, and the stream's task, which ends when the stream does.
    struct Peer {
        gets: mpsc::Receiver<Message>,
        says: mpsc::UnboundedSender<Message>,
        ended: tokio::task::JoinHandle<()>,
        tasks: TaskTracker,
        stop: CancellationToken,
        presence: Arc<crate::presence::Presence>,
    }

    /// Room for more frames than any test here sends a peer that doesn't read them.
    const ROOMY: usize = 1024;

    fn peer(store: &Writer) -> Peer {
        peer_of(store, None, ROOMY)
    }

    /// The same, for a device's stream that ends with `device`, whose writer waits once `room`
    /// frames are queued for the peer and unread.
    fn peer_of(store: &Writer, device: Option<Cut>, room: usize) -> Peer {
        let epoch = store.reader().unwrap().reads().epoch().unwrap();
        let (to_peer, gets) = mpsc::channel(room);
        let (says, from_peer) = mpsc::unbounded_channel::<Message>();
        let sink = futures_util::sink::unfold(to_peer, |to: mpsc::Sender<Message>, m| async move {
            to.send(m).await.map(|()| to)
        });
        let heard = futures_util::stream::unfold(from_peer, |mut from| async move {
            let message = from.recv().await?;
            Some((Ok::<_, std::convert::Infallible>(message), from))
        });
        let stop = CancellationToken::new();
        let presence = Arc::new(crate::presence::Presence::default());
        let how = Streaming {
            store: store.clone(),
            stop: stop.clone(),
            device,
            heartbeat: BEAT,
            presence: Arc::clone(&presence),
        };
        let tasks = TaskTracker::new();
        let ended = tasks.spawn(over(sink, heard, Cursor { epoch, after: 0 }, how, None));
        Peer {
            gets,
            says,
            ended,
            tasks,
            stop,
            presence,
        }
    }

    impl Peer {
        /// Answers each ping as a browser does, handing on the ids of the events it is sent.
        fn answering(self) -> (mpsc::UnboundedReceiver<u64>, tokio::task::JoinHandle<()>) {
            let Self {
                mut gets,
                says,
                ended,
                tasks,
                ..
            } = self;
            let (ids, events) = mpsc::unbounded_channel();
            tasks.spawn(async move {
                while let Some(message) = gets.recv().await {
                    match message {
                        Message::Ping(_) => {
                            let _ = says.send(Message::Pong(Bytes::new()));
                        }
                        Message::Text(text) => {
                            let frame: serde_json::Value = serde_json::from_str(&text).unwrap();
                            let _ = ids.send(frame["event"]["id"].as_u64().unwrap());
                        }
                        _ => {}
                    }
                }
            });
            (events, ended)
        }
    }

    fn writer(dir: &TempDir) -> (Writer, crate::writer::Thread) {
        let path = dir.path().join("bazhen.db");
        crate::writer::start(Store::open(&path).unwrap(), &path).unwrap()
    }

    async fn appended(store: &Writer, n: u8) -> u64 {
        store
            .run(move |store| store.write(|w| w.append(&created(n))))
            .await
            .unwrap()
            .unwrap()
    }

    #[test]
    fn sends_a_stream_its_device_ended_before_it_opened_nothing_but_a_policy_close() {
        let dir = TempDir::new("stream-revoked");
        let (store, thread) = writer(&dir);
        paused().block_on(async {
            appended(&store, 1).await;
            let holds = crate::devices::Holds::default();
            holds.revoke("dev_1");
            let hold = holds.hold("dev_1", &CancellationToken::new(), true);
            let mut peer = peer_of(&store, Some(hold.cut().clone()), ROOMY);
            peer.ended.await.unwrap();
            let mut got = Vec::new();
            while let Ok(message) = peer.gets.try_recv() {
                got.push(message);
            }
            assert_eq!(got, vec![closing(close_code::POLICY, "")]);
        });
        thread.finish();
    }

    #[test]
    fn closes_a_device_s_streams_revoked_as_the_daemon_stops_as_revoked() {
        let dir = TempDir::new("stream-revoked-stopping");
        let (store, thread) = writer(&dir);
        paused().block_on(async {
            let holds = crate::devices::Holds::default();
            let daemon = CancellationToken::new();
            // Many, since a stream that hears both at once takes either: each must close as
            // revoked.
            let mut streams: Vec<_> = (0..16)
                .map(|_| {
                    let hold = holds.hold("dev_1", &daemon, true);
                    let peer = peer_of(&store, Some(hold.cut().clone()), ROOMY);
                    (hold, peer)
                })
                .collect();
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            holds.revoke("dev_1");
            daemon.cancel();
            for (_, peer) in &streams {
                peer.stop.cancel();
            }
            let mut closes = Vec::new();
            for (_, peer) in &mut streams {
                closes.push(peer.closed().await);
            }
            assert_eq!(closes, vec![closing(close_code::POLICY, ""); streams.len()]);
        });
        thread.finish();
    }

    #[test]
    fn sends_a_device_revoked_mid_page_none_of_the_page_still_queued_but_its_policy_close() {
        let dir = TempDir::new("stream-revoked-mid-page");
        let (store, thread) = writer(&dir);
        paused().block_on(async {
            for n in 1..=5 {
                appended(&store, n).await;
            }
            let holds = crate::devices::Holds::default();
            let hold = holds.hold("dev_1", &CancellationToken::new(), true);
            let mut peer = peer_of(&store, Some(hold.cut().clone()), 1);
            // On a paused clock, a sleep ends only once every other task has nothing left to do.
            let idle = || tokio::time::sleep(std::time::Duration::from_millis(1));
            // The first frame waits in the peer's room, the second in the writer's send.
            idle().await;
            holds.revoke("dev_1");
            idle().await;
            let mut got = Vec::new();
            while let Some(message) = peer.gets.recv().await {
                got.push(message);
            }
            let texts = got.iter().filter(|m| matches!(m, Message::Text(_))).count();
            assert_eq!(
                (texts, got.len(), got.last()),
                (2, 3, Some(&closing(close_code::POLICY, ""))),
                "{got:?}"
            );
        });
        thread.finish();
    }

    impl Peer {
        /// Waits for the daemon's close, returning what came with it.
        async fn closed(&mut self) -> Message {
            loop {
                match self.gets.recv().await {
                    Some(message @ Message::Close(_)) => return message,
                    Some(_) => {}
                    None => panic!("ended with no close"),
                }
            }
        }
    }

    #[test]
    fn counts_a_page_in_sight_as_its_stream_says_and_none_once_the_stream_ends() {
        let dir = TempDir::new("stream-presence");
        let (store, thread) = writer(&dir);
        paused().block_on(async {
            let peer = peer(&store);
            let presence = Arc::clone(&peer.presence);
            let says = |visible: bool| {
                let report = format!(r#"{{"type":"visibility","visible":{visible}}}"#);
                peer.says.send(Message::text(report)).unwrap();
            };
            let heard = || async {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                presence.seen(Instant::now())
            };
            let unsaid = heard().await;
            says(true);
            let seen = heard().await;
            says(false);
            let out_of_sight = heard().await;
            says(true);
            let again = heard().await;
            peer.stop.cancel();
            drop(peer.says);
            peer.ended.await.unwrap();
            assert_eq!(
                [
                    unsaid,
                    seen,
                    out_of_sight,
                    again,
                    presence.seen(Instant::now())
                ],
                [false, true, false, true, false]
            );
        });
        thread.finish();
    }

    #[test]
    fn reads_a_client_that_never_answers_the_close_until_it_may_take_no_longer() {
        let dir = TempDir::new("stream-close-unanswered");
        let (store, thread) = writer(&dir);
        paused().block_on(async {
            let mut peer = peer(&store);
            let start = Instant::now();
            peer.stop.cancel();
            assert_eq!(peer.closed().await, closing(close_code::AWAY, ""));
            let says = peer.says.clone();
            peer.tasks.spawn(async move {
                let report = r#"{"type":"visibility","visible":true}"#;
                while says.send(Message::text(report)).is_ok() {
                    tokio::time::sleep(BEAT.every / 4).await;
                }
            });
            peer.ended.await.unwrap();
            assert_eq!(start.elapsed(), BEAT.close_within());
        });
        thread.finish();
    }

    #[test]
    fn ends_at_once_once_a_client_answers_the_daemon_s_close() {
        let dir = TempDir::new("stream-close-answered");
        let (store, thread) = writer(&dir);
        paused().block_on(async {
            let mut peer = peer(&store);
            let start = Instant::now();
            peer.stop.cancel();
            peer.closed().await;
            peer.says.send(Message::Close(None)).unwrap();
            peer.ended.await.unwrap();
            assert_eq!(start.elapsed(), std::time::Duration::ZERO);
        });
        thread.finish();
    }

    #[test]
    fn answers_a_client_that_closes_while_the_daemon_s_close_waits_and_ends_at_once() {
        let dir = TempDir::new("stream-close-crossed");
        let (store, thread) = writer(&dir);
        paused().block_on(async {
            for n in 1..=3 {
                appended(&store, n).await;
            }
            let mut peer = peer_of(&store, None, 1);
            let start = Instant::now();
            // On a paused clock, a sleep ends only once every other task has nothing left to do.
            let idle = || tokio::time::sleep(std::time::Duration::from_millis(1));
            peer.stop.cancel();
            idle().await;
            // The page waits on the peer, the daemon's close behind it, as the peer closes.
            peer.says.send(Message::Close(None)).unwrap();
            idle().await;
            let mut got = Vec::new();
            while let Some(message) = peer.gets.recv().await {
                got.push(message);
            }
            peer.ended.await.unwrap();
            assert_eq!(
                (got.len(), got.last(), start.elapsed()),
                (
                    4,
                    Some(&closing(close_code::AWAY, "")),
                    std::time::Duration::from_millis(2)
                )
            );
        });
        thread.finish();
    }

    #[test]
    fn ends_a_client_that_stops_answering_pings() {
        let dir = TempDir::new("stream-silent");
        let (store, thread) = writer(&dir);
        paused().block_on(async {
            let mut peer = peer(&store);
            let start = Instant::now();
            tokio::time::sleep(BEAT.every * 3 / 2).await;
            assert!(matches!(peer.gets.try_recv(), Ok(Message::Ping(_))));
            assert!(
                !peer.ended.is_finished(),
                "ended before its ping was due an answer"
            );
            peer.ended.await.unwrap();
            assert_eq!(start.elapsed(), BEAT.every * 2);
            drop(peer.says);
        });
        thread.finish();
    }

    #[test]
    fn keeps_a_client_that_answers_pings() {
        let dir = TempDir::new("stream-answering");
        let (store, thread) = writer(&dir);
        paused().block_on(async {
            let (mut events, ended) = peer(&store).answering();
            tokio::time::sleep(BEAT.every * 10).await;
            assert!(!ended.is_finished(), "ended a client that answers");
            let id = appended(&store, 1).await;
            assert_eq!(events.recv().await, Some(id));
        });
        thread.finish();
    }

    #[test]
    fn keeps_a_client_that_answers_after_the_daemon_stalls_for_beats() {
        let dir = TempDir::new("stream-stalled");
        let (store, thread) = writer(&dir);
        paused().block_on(async {
            let first = appended(&store, 1).await;
            let (mut events, ended) = peer(&store).answering();
            assert_eq!(events.recv().await, Some(first));
            // The clock jumps three beats while no task runs, as a daemon stalled would find it.
            tokio::time::advance(BEAT.every * 3).await;
            tokio::time::sleep(BEAT.every * 5).await;
            assert!(
                !ended.is_finished(),
                "ended a client that had no turn to answer"
            );
            let id = appended(&store, 2).await;
            assert_eq!(events.recv().await, Some(id));
        });
        thread.finish();
    }

    #[test]
    fn keeps_a_client_that_sends_no_pongs_while_it_keeps_reporting() {
        let dir = TempDir::new("stream-reporting");
        let (store, thread) = writer(&dir);
        paused().block_on(async {
            let mut peer = peer(&store);
            let says = peer.says.clone();
            // It reports a quarter-beat apart for as long as it is heard, never answering a ping.
            peer.tasks.spawn(async move {
                let report = r#"{"type":"visibility","visible":true}"#;
                while says.send(Message::text(report)).is_ok() {
                    tokio::time::sleep(BEAT.every / 4).await;
                }
            });
            tokio::time::sleep(BEAT.every * 10).await;
            assert!(
                !peer.ended.is_finished(),
                "ended a client that keeps reporting"
            );
            let id = appended(&store, 1).await;
            let sent = loop {
                match peer.gets.recv().await {
                    Some(Message::Text(text)) => break text,
                    Some(_) => {}
                    None => panic!("ended a client that keeps reporting"),
                }
            };
            let frame: serde_json::Value = serde_json::from_str(&sent).unwrap();
            assert_eq!(frame["event"]["id"].as_u64(), Some(id));
        });
        thread.finish();
    }

    #[test]
    fn ends_a_client_whose_frame_is_over_a_kibibyte() {
        let daemon = Daemon::start("stream-oversized");
        let mut ws = daemon.follow(0);
        ws.send(tungstenite::Message::text(
            "x".repeat(EVENT_FRAME_MAX_BYTES + 1),
        ))
        .unwrap();
        assert!(
            !matches!(heard(&mut ws), Some(frame) if frame["type"] == "event"),
            "still streaming"
        );
        assert_eq!(heard(&mut ws), None);
    }

    /// Writes a row of type `kind` straight into the log, as a build with other types would.
    fn stored(dir: &TempDir, kind: &str, payload: &str) {
        let db = rusqlite::Connection::open(dir.path().join("bazhen.db")).unwrap();
        db.execute(
            "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
             VALUES ((SELECT id FROM host), '2026-11-01T00:00:00.000Z', ?1, 'task', 't',
               'system', ?2)",
            (kind, payload),
        )
        .unwrap();
    }

    #[test]
    fn fails_a_page_holding_an_event_that_wont_frame_sending_none_of_it() {
        let dir = TempDir::new("feed-broken");
        let (mut store, mut feed) = opened(&dir);
        append(&mut store, 1);
        stored(&dir, "task.created", r#""brief""#);
        assert!(matches!(feed.next(store.reads()), Err(Broke::Frame(_))));
        assert!(matches!(feed.next(store.reads()), Err(Broke::Frame(_))));
    }

    #[test]
    fn sends_a_page_holding_a_type_this_build_does_not_know_and_goes_on_past_it() {
        let dir = TempDir::new("feed-unknown");
        let (mut store, mut feed) = opened(&dir);
        let first = append(&mut store, 1);
        stored(&dir, "task.exploded", r#"{"brief":"s3cret"}"#);
        let last = append(&mut store, 2);
        let page = feed.next(store.reads()).unwrap();
        let Next::Send(frames) = &page else {
            panic!("sent nothing: {page:?}");
        };
        let unknown: serde_json::Value = serde_json::from_str(&frames[1]).unwrap();
        assert_eq!(
            (&unknown["event"]["type"], &unknown["event"]["payload"]),
            (&serde_json::json!("task.exploded"), &serde_json::json!({}))
        );
        feed.written();
        let after = feed.next(store.reads()).unwrap();
        assert_eq!(
            (ids(&page), ids(&after)),
            (vec![first, first + 1], vec![last])
        );
    }

    #[test]
    fn a_frame_for_the_writer_shows_its_kind_and_length_but_never_its_message() {
        let text = super::Out {
            message: axum::extract::ws::Message::Text(r#"{"brief":"export TOKEN=s3cret"}"#.into()),
            ends_page: true,
        };
        hides_the_secret(&text, &["message: Text(31)", "ends_page: true"]);
        let binary = super::Out {
            message: axum::extract::ws::Message::Binary(b"export TOKEN=s3cret".as_slice().into()),
            ends_page: false,
        };
        hides_the_secret(&binary, &["message: Binary(19)", "ends_page: false"]);
    }
}
