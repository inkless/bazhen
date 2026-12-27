//! Each listener's connections, served under the limits Node's HTTP server keeps by default, so a
//! client that sends slowly, sends too much, or opens connections without end can't hold the
//! daemon: axum's own `serve` has no timer at all.

use std::convert::Infallible;
use std::future::Future as _;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::http::{HeaderValue, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::serve::Listener;
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tokio_util::task::task_tracker::TaskTrackerToken;
use tower::ServiceExt;

use crate::peer::PeerSocket;

/// What a listener allows each connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    /// Node's `headersTimeout`: how long a request's head may take to arrive, timed from when
    /// the connection is ready for one, so an idle connection is closed after it too.
    pub(crate) head: Duration,
    /// Node's `requestTimeout`: how long a request's body may take to arrive, timed from when its
    /// head has, before it is answered 408; its answer may take longer. `None` for none, as the
    /// TypeScript daemon's socket set it to 0.
    pub(crate) request: Option<Duration>,
    /// Node's `maxHeaderSize`: a request whose head, its start line included, is longer is
    /// answered 431.
    pub(crate) head_bytes: usize,
    /// How many connections are served at once. A later one waits in the backlog until one
    /// ends, so connections to one listener can't take the descriptors the other needs.
    pub(crate) connections: usize,
    /// How long a connection hyper ends still reads what its client sends: [`LINGER`].
    pub(crate) linger: Duration,
}

/// The loopback HTTP listener's limits: Node's defaults.
pub(crate) const HTTP: Limits = Limits {
    head: Duration::from_secs(60),
    request: Some(Duration::from_secs(300)),
    head_bytes: 16 * 1024,
    connections: 128,
    linger: LINGER,
};

/// The fewest connections the socket serves at once, however few descriptors the daemon has.
const SOCKET_MIN: usize = 64;

/// The most connections the socket serves at once, however many descriptors the daemon has.
pub(crate) const SOCKET_MAX: usize = 1024;

/// The descriptors kept for all but connections: the store's readers, the holders' and the
/// channels' sockets, and the daemon's own files.
const RESERVED: usize = 256;

/// The socket's limits: HTTP's, with no request timeout, and as many connections as
/// [`socket_connections`] says the soft limit `soft` leaves room for.
pub(crate) fn socket(soft: Option<u64>) -> Limits {
    Limits {
        request: None,
        connections: socket_connections(soft),
        ..HTTP
    }
}

/// The connections the socket serves at once, with the soft limit on open files at `soft`, `None`
/// for infinite: half what is left once HTTP's connections and [`RESERVED`] are, as each of its
/// connections may hold a descriptor of the daemon's besides its own, within
/// [`SOCKET_MIN`]..=[`SOCKET_MAX`].
fn socket_connections(soft: Option<u64>) -> usize {
    let Some(soft) = soft else {
        return SOCKET_MAX;
    };
    let soft = usize::try_from(soft).unwrap_or(usize::MAX);
    let spare = soft.saturating_sub(HTTP.connections + RESERVED) / 2;
    spare.clamp(SOCKET_MIN, SOCKET_MAX)
}

/// The socket's limits with HTTP's connections, for tests that need no more.
#[cfg(test)]
pub(crate) const SOCKET: Limits = Limits {
    request: None,
    ..HTTP
};

/// A connection's place under its listener's cap and in its tracker, which every request on it
/// carries: a WebSocket route moves it into the task its upgraded socket runs in, so the socket
/// counts against the cap and the drain until it closes, not just until the upgrade.
#[derive(Debug, Clone)]
pub(crate) struct Held {
    _place: Arc<(OwnedSemaphorePermit, TaskTrackerToken)>,
}

#[cfg(test)]
impl Held {
    /// A place held by `permit` under a cap and `token` in a tracker, as a connection's is.
    pub(crate) fn of(permit: OwnedSemaphorePermit, token: TaskTrackerToken) -> Self {
        Self {
            _place: Arc::new((permit, token)),
        }
    }
}

/// Whether a connection's request is held open for its answer, as a waiter is. When the daemon
/// stops, a held connection is dropped unanswered, so its client asks again of the next daemon;
/// one that answered quiet would end its client instead.
#[derive(Debug, Clone)]
pub(crate) struct Holdable(Arc<watch::Sender<bool>>);

/// When a request's head was read, the earliest the daemon sees it: a hook's client started its
/// own wait before then.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Arrived(pub(crate) std::time::Instant);

/// A request held open, until it is dropped.
#[derive(Debug)]
pub(crate) struct Holding(Arc<watch::Sender<bool>>);

impl Holdable {
    pub(crate) fn hold(&self) -> Holding {
        self.0.send_replace(true);
        Holding(Arc::clone(&self.0))
    }
}

impl Drop for Holding {
    fn drop(&mut self) {
        self.0.send_replace(false);
    }
}

/// A connection's own socket, kept for its requests to read who is at the other end: a Unix
/// socket's, which the kernel names the peer of; a TCP connection's two addresses, by which the
/// processes holding the caller's socket are found. `backlogged` when it may have waited in the
/// listener's backlog for as long as the daemon was at its connection cap.
pub(crate) trait Connected {
    fn peer(&self, backlogged: bool) -> Option<PeerSocket>;

    /// Readies a connection just accepted to be served.
    fn ready(&self) {}
}

impl Connected for tokio::net::TcpStream {
    /// Without `TCP_NODELAY`, Nagle's algorithm holds a small write, as a keystroke's echo is,
    /// behind an earlier one until the client's delayed ACK: 40 ms on Linux.
    fn ready(&self) {
        if let Err(err) = self.set_nodelay(true) {
            let peer = self.peer_addr().map_or_else(
                |err| format!("an unread address ({err})"),
                |peer| peer.to_string(),
            );
            tracing::warn!("can't set TCP_NODELAY on the connection from {peer}: {err}");
        }
    }

    fn peer(&self, _backlogged: bool) -> Option<PeerSocket> {
        Some(PeerSocket::tcp_accepted_now(
            std::os::fd::AsFd::as_fd(self),
            self.peer_addr(),
            self.local_addr(),
        ))
    }
}

impl Connected for tokio::net::UnixStream {
    fn peer(&self, backlogged: bool) -> Option<PeerSocket> {
        let socket = std::os::fd::AsFd::as_fd(self);
        Some(if backlogged {
            PeerSocket::backlogged_now(socket)
        } else {
            PeerSocket::accepted_now(socket)
        })
    }
}

/// Serves `router` on `listener` until `stop`. Then it stops accepting, calls `stopped` while it
/// still listens, so a socket file `stopped` removes never refuses a connection, closes the
/// listener, and asks each open connection to end once it has answered the request it is on; an
/// upgraded one is its route's to end. Every connection is a task on `tracker`, so waiting on it
/// waits on them, and every request carries its connection's `PeerSocket`.
///
/// A connection the listener's backlog held while every place was taken may have waited there
/// for as long as they were: each accepted from the backlog, with no wait, after the cap was
/// reached and before the backlog was next found empty, is marked as such (`Connected::peer`).
pub(crate) async fn serve_on<L>(
    mut listener: L,
    router: Router,
    limits: Limits,
    stop: CancellationToken,
    tracker: TaskTracker,
    stopped: impl FnOnce(),
) where
    L: Listener,
    L::Io: Connected,
{
    let open = Arc::new(Semaphore::new(limits.connections));
    // Whether every place was taken since the backlog was last found empty.
    let mut capped = false;
    loop {
        let permit = if let Ok(permit) = Arc::clone(&open).try_acquire_owned() {
            permit
        } else {
            capped = true;
            let Some(Ok(permit)) = stop
                .run_until_cancelled(Arc::clone(&open).acquire_owned())
                .await
            else {
                break;
            };
            permit
        };
        let mut accepting = std::pin::pin!(listener.accept());
        let queued = std::future::poll_fn(|cx| Poll::Ready(accepting.as_mut().poll(cx))).await;
        let io = if let Poll::Ready((io, _)) = queued {
            io
        } else {
            capped = false;
            let Some((io, _)) = stop.run_until_cancelled(accepting).await else {
                break;
            };
            io
        };
        let router = router.clone();
        let held = Held {
            _place: Arc::new((permit, tracker.token())),
        };
        // Read at once, on this loop: a hop to a blocking thread would give a process the
        // connection was handed to longer to touch it before its connector is pinned.
        let peer = io.peer(capped);
        io.ready();
        let holding = Arc::new(watch::channel(false).0);
        let holdable = Holdable(Arc::clone(&holding));
        let service = service_fn(move |mut request: Request<Incoming>| {
            request
                .extensions_mut()
                .insert(Arrived(std::time::Instant::now()));
            request.extensions_mut().insert(held.clone());
            request.extensions_mut().insert(holdable.clone());
            if let Some(peer) = &peer {
                request.extensions_mut().insert(peer.clone());
            }
            answer(router.clone(), limits.request, request)
        });
        let connection = http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(limits.head)
            .max_header_size(limits.head_bytes)
            .serve_connection(TokioIo::new(Lingering::new(io, limits.linger)), service)
            .with_upgrades();
        let stopping = stop.clone();
        tracker.spawn(async move {
            let mut connection = std::pin::pin!(connection);
            // A connection that fails, as one the client drops does, has no one to tell.
            tokio::select! {
                _ = connection.as_mut() => return,
                () = stopping.cancelled() => connection.as_mut().graceful_shutdown(),
            }
            let mut held = holding.subscribe();
            tokio::select! {
                _ = connection => {}
                // Dropped, the connection ends with no answer.
                _ = held.wait_for(|held| *held) => {}
            }
        });
    }
    stopped();
    drop(listener);
}

/// `request`'s answer from `router`, or 408 if its body isn't received within `limit`, as Node's
/// `requestTimeout` times receiving the request, not answering it: a wait may be answered later.
async fn answer(
    router: Router,
    limit: Option<Duration>,
    request: Request<Incoming>,
) -> Result<Response, Infallible> {
    let Some(limit) = limit else {
        return router.oneshot(request).await;
    };
    let late = Arc::new(AtomicBool::new(false));
    let by = Box::pin(tokio::time::sleep(limit));
    let request = request.map(|body| {
        axum::body::Body::new(Received {
            body,
            by,
            late: Arc::clone(&late),
        })
    });
    let answered = router.oneshot(request).await?;
    // Whatever the route made of a body cut short, it wasn't received in time.
    Ok(if late.load(Ordering::Relaxed) {
        timed_out()
    } else {
        answered
    })
}

/// A request's body, cut short once its deadline passes before all of it is received. What has
/// arrived by then is still read, however late.
struct Received {
    body: Incoming,
    by: Pin<Box<tokio::time::Sleep>>,
    late: Arc<AtomicBool>,
}

/// What reading a body past its deadline fails with.
#[derive(Debug, thiserror::Error)]
#[error("the request's body wasn't received in time")]
struct Late;

impl Body for Received {
    type Data = Bytes;
    type Error = axum::BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let this = self.get_mut();
        if let Poll::Ready(frame) = Pin::new(&mut this.body).poll_frame(cx) {
            return Poll::Ready(frame.map(|frame| frame.map_err(Into::into)));
        }
        if this.by.as_mut().poll(cx).is_pending() {
            return Poll::Pending;
        }
        this.late.store(true, Ordering::Relaxed);
        Poll::Ready(Some(Err(Late.into())))
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// Node's answer to a request that took too long: 408, and the connection closed.
fn timed_out() -> Response {
    (
        StatusCode::REQUEST_TIMEOUT,
        [(header::CONNECTION, HeaderValue::from_static("close"))],
    )
        .into_response()
}

/// How long a closing connection still reads what its client sends: closed sooner, a body that
/// arrives after its answer draws a reset (RST), which on macOS discards the unread answer.
const LINGER: Duration = Duration::from_millis(500);

/// The most a closing connection reads and drops before it closes anyway.
const LINGER_BYTES: usize = 256 * 1024;

/// A connection's stream, closed as a lingering close when hyper ends the connection: its
/// shutdown shuts the write half, so the client sees its answer end, then reads and drops what the
/// client still sends until the client closes its own half, for at most `linger` and
/// [`LINGER_BYTES`]. A request refused before its body is read leaves that body on its way, and
/// hyper reads no more of it.
struct Lingering<I> {
    io: I,
    linger: Duration,
    closing: Option<Closing>,
}

struct Closing {
    by: Pin<Box<tokio::time::Sleep>>,
    dropped: usize,
}

impl<I> Lingering<I> {
    fn new(io: I, linger: Duration) -> Self {
        Self {
            io,
            linger,
            closing: None,
        }
    }
}

impl<I: AsyncRead + Unpin> AsyncRead for Lingering<I> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().io).poll_read(cx, buf)
    }
}

impl<I: AsyncRead + AsyncWrite + Unpin> AsyncWrite for Lingering<I> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().io).poll_write(cx, buf)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().io).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().io).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let Self {
            io,
            linger,
            closing,
        } = self.get_mut();
        if closing.is_none() {
            match Pin::new(&mut *io).poll_shutdown(cx) {
                Poll::Ready(Ok(())) => {}
                not_shut => return not_shut,
            }
        }
        let closing = closing.get_or_insert_with(|| Closing {
            by: Box::pin(tokio::time::sleep(*linger)),
            dropped: 0,
        });
        let mut scratch = [0; 8 * 1024];
        while closing.dropped < LINGER_BYTES {
            let mut read = ReadBuf::new(&mut scratch);
            match Pin::new(&mut *io).poll_read(cx, &mut read) {
                Poll::Ready(Ok(())) if read.filled().is_empty() => return Poll::Ready(Ok(())),
                Poll::Ready(Ok(())) => closing.dropped += read.filled().len(),
                Poll::Ready(Err(_)) => return Poll::Ready(Ok(())),
                Poll::Pending => return closing.by.as_mut().poll(cx).map(Ok),
            }
        }
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use axum::Extension;
    use axum::body::Bytes;
    use axum::extract::{State, WebSocketUpgrade};
    use axum::routing::{get, post};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    use super::*;

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(4096))]

        /// Whatever the soft limit, the socket serves within its bounds, and never fewer for a
        /// higher one; most of the limits drawn are the low ones where its count moves.
        #[test]
        fn serves_between_its_least_and_most_on_the_socket_more_as_the_limit_rises(
            soft in proptest::prop_oneof![0..4096_u64, proptest::prelude::any::<u64>()],
            more in proptest::prop_oneof![0..4096_u64, proptest::prelude::any::<u64>()],
        ) {
            let served = socket_connections(Some(soft));
            proptest::prop_assert!((SOCKET_MIN..=SOCKET_MAX).contains(&served), "{served}");
            let higher = socket_connections(Some(soft.saturating_add(more)));
            proptest::prop_assert!(higher >= served, "{soft}: {served}, then {higher}");
            proptest::prop_assert!(socket_connections(None) >= higher);
        }
    }

    #[test]
    fn serves_its_least_on_the_socket_at_a_low_limit_and_its_most_at_a_high_one() {
        let counts = [0, 255, 256, 384, 512, 1024, 2432, 8192, u64::MAX]
            .map(|soft| socket_connections(Some(soft)));
        assert_eq!(counts, [64, 64, 64, 64, 64, 320, 1024, 1024, 1024]);
        assert_eq!(socket_connections(None), SOCKET_MAX);
    }

    const SHORT: Limits = Limits {
        head: Duration::from_millis(300),
        request: Some(Duration::from_millis(300)),
        head_bytes: 16 * 1024,
        connections: 1,
        linger: LINGER,
    };

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    /// A listener on loopback serving `/` and `/echo`, which reads the whole body, under
    /// `limits`, and its address.
    async fn serving(limits: Limits) -> (std::net::SocketAddr, CancellationToken, TaskTracker) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = Router::new()
            .route("/", get(|| async { "ok" }))
            .route("/echo", post(|body: Bytes| async move { body }))
            .route("/held", post(held))
            .route("/later", post(read_later))
            .route("/refused", post(refused))
            .route("/ws", get(held_open));
        let stop = CancellationToken::new();
        let tracker = TaskTracker::new();
        tracker.spawn(serve_on(
            listener,
            router,
            limits,
            stop.clone(),
            tracker.clone(),
            || {},
        ));
        (address, stop, tracker)
    }

    /// Longer than [`SHORT`]'s request limit.
    const PAST_THE_LIMIT: Duration = Duration::from_millis(600);

    /// The body, read at once and answered once past the request limit.
    async fn held(body: Bytes) -> Bytes {
        tokio::time::sleep(PAST_THE_LIMIT).await;
        body
    }

    /// The body, read only once past the request limit.
    async fn read_later(request: axum::extract::Request) -> Bytes {
        tokio::time::sleep(PAST_THE_LIMIT).await;
        axum::body::to_bytes(request.into_body(), 1024)
            .await
            .unwrap()
    }

    /// A refusal that leaves the body unread, as the daemon's guards refuse a request.
    async fn refused() -> StatusCode {
        StatusCode::FORBIDDEN
    }

    /// A WebSocket that holds its connection's place until the client closes it.
    async fn held_open(ws: WebSocketUpgrade, Extension(held): Extension<Held>) -> Response {
        ws.on_upgrade(move |mut socket| async move {
            let _held = held;
            while let Some(Ok(_)) = socket.recv().await {}
        })
    }

    const UPGRADE: &[u8] =
        b"GET /ws HTTP/1.1\r\nhost: x\r\nconnection: upgrade\r\nupgrade: websocket\r\n\
        sec-websocket-version: 13\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";

    /// A WebSocket to `/ws`, once its upgrade is answered.
    async fn upgraded(address: std::net::SocketAddr) -> TcpStream {
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream.write_all(UPGRADE).await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await.unwrap());
        }
        assert!(
            head.starts_with(b"HTTP/1.1 101 "),
            "{}",
            String::from_utf8_lossy(&head)
        );
        stream
    }

    #[test]
    fn counts_an_upgraded_socket_against_its_limit_until_it_closes() {
        runtime().block_on(async {
            let (address, _stop, _tracker) = serving(HTTP).await;
            let mut sockets = Vec::new();
            for _ in 0..HTTP.connections {
                sockets.push(upgraded(address).await);
            }
            let mut next = TcpStream::connect(address).await.unwrap();
            next.write_all(GET).await.unwrap();
            assert_eq!(read_for(&mut next, Duration::from_millis(300)).await, "");
            drop(sockets.pop());
            let answer = read_for(&mut next, Duration::from_secs(5)).await;
            assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
        });
    }

    #[test]
    fn drains_an_upgraded_socket_as_a_connection_until_it_closes() {
        runtime().block_on(async {
            let (address, stop, tracker) = serving(SHORT).await;
            let socket = upgraded(address).await;
            stop.cancel();
            tracker.close();
            let drained = tokio::time::timeout(Duration::from_millis(300), tracker.wait()).await;
            assert!(drained.is_err(), "drained with a socket open");
            drop(socket);
            tokio::time::timeout(Duration::from_secs(5), tracker.wait())
                .await
                .unwrap();
        });
    }

    /// Never answers, and says on the channel once no one waits for the answer.
    async fn unanswered(State(left): State<tokio::sync::mpsc::Sender<&'static str>>) {
        let _left = Left(left.clone());
        left.send("asked").await.unwrap();
        std::future::pending::<()>().await;
    }

    struct Left(tokio::sync::mpsc::Sender<&'static str>);

    impl Drop for Left {
        fn drop(&mut self) {
            let _ = self.0.try_send("left");
        }
    }

    #[test]
    fn drops_a_request_once_its_client_is_gone() {
        runtime().block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let (left, mut told) = tokio::sync::mpsc::channel(2);
            let router = Router::new().route("/", get(unanswered)).with_state(left);
            let (stop, tracker) = (CancellationToken::new(), TaskTracker::new());
            let serving = serve_on(listener, router, HTTP, stop, tracker.clone(), || {});
            tracker.spawn(serving);
            let mut client = TcpStream::connect(address).await.unwrap();
            client.write_all(GET).await.unwrap();
            assert_eq!(told.recv().await, Some("asked"));
            drop(client);
            let left = tokio::time::timeout(Duration::from_secs(5), told.recv()).await;
            assert_eq!(left, Ok(Some("left")));
        });
    }

    /// What the server sends on `stream` until it closes it, or what it sent by `within`.
    async fn read_for(stream: &mut TcpStream, within: Duration) -> String {
        let mut got = Vec::new();
        let _ = tokio::time::timeout(within, stream.read_to_end(&mut got)).await;
        String::from_utf8_lossy(&got).into_owned()
    }

    const GET: &[u8] = b"GET / HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n";

    #[test]
    fn sets_no_delay_on_each_tcp_connection_it_accepts() {
        use axum::serve::ListenerExt as _;
        runtime().block_on(async {
            let accepted = Arc::new(std::sync::Mutex::new(Vec::new()));
            let kept = Arc::clone(&accepted);
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let listener = listener.tap_io(move |tcp| {
                let socket = std::os::fd::AsFd::as_fd(tcp).try_clone_to_owned().unwrap();
                kept.lock().unwrap().push(std::net::TcpStream::from(socket));
            });
            let stop = CancellationToken::new();
            let tracker = TaskTracker::new();
            tracker.spawn(serve_on(
                listener,
                Router::new().route("/", get(|| async { "ok" })),
                HTTP,
                stop.clone(),
                tracker.clone(),
                || {},
            ));
            for _ in 0..2 {
                let mut stream = TcpStream::connect(address).await.unwrap();
                stream.write_all(GET).await.unwrap();
                let said = read_for(&mut stream, Duration::from_secs(5)).await;
                assert!(said.starts_with("HTTP/1.1 200 OK"), "{said}");
            }
            let no_delay: Vec<bool> = accepted
                .lock()
                .unwrap()
                .iter()
                .map(|socket| socket.nodelay().unwrap())
                .collect();
            assert_eq!(no_delay, [true, true]);
            stop.cancel();
        });
    }

    #[test]
    fn closes_a_connection_whose_head_takes_too_long_and_answers_one_that_doesnt() {
        runtime().block_on(async {
            let (address, _stop, _tracker) = serving(SHORT).await;
            let mut slow = TcpStream::connect(address).await.unwrap();
            slow.write_all(b"GET / HTTP/1.1\r\nhost: x\r\n")
                .await
                .unwrap();
            let started = Instant::now();
            let said = read_for(&mut slow, Duration::from_secs(5)).await;
            let waited = started.elapsed();
            assert!(!said.contains("200 OK"), "{said}");
            assert!(waited < Duration::from_secs(2), "{waited:?}");
            let mut quick = TcpStream::connect(address).await.unwrap();
            quick.write_all(GET).await.unwrap();
            let said = read_for(&mut quick, Duration::from_secs(5)).await;
            assert!(said.starts_with("HTTP/1.1 200 OK"), "{said}");
        });
    }

    #[test]
    fn answers_408_to_a_request_whose_body_takes_too_long() {
        runtime().block_on(async {
            let (address, _stop, _tracker) = serving(SHORT).await;
            let mut slow = TcpStream::connect(address).await.unwrap();
            slow.write_all(b"POST /echo HTTP/1.1\r\nhost: x\r\ncontent-length: 10\r\n\r\nabc")
                .await
                .unwrap();
            let started = Instant::now();
            let said = read_for(&mut slow, Duration::from_secs(5)).await;
            let waited = started.elapsed();
            assert!(said.starts_with("HTTP/1.1 408"), "{said}");
            // Closed once answered, not left open until the client gives up.
            assert!(waited < Duration::from_secs(2), "{waited:?}");
        });
    }

    #[test]
    fn reads_a_body_that_arrives_after_its_refusal_rather_than_resetting_the_client() {
        runtime().block_on(async {
            // Past any stall between the client's reads and writes, so only its close ends the
            // linger.
            let (address, stop, tracker) = serving(Limits {
                linger: Duration::from_secs(60),
                ..SHORT
            })
            .await;
            let mut client = TcpStream::connect(address).await.unwrap();
            client
                .write_all(b"POST /refused HTTP/1.1\r\nhost: x\r\nconnection: close\r\ncontent-length: 2\r\n\r\n")
                .await
                .unwrap();
            let said = read_for(&mut client, Duration::from_secs(5)).await;
            client.write_all(b"{}").await.unwrap();
            let shut = client.shutdown().await.map_err(|err| err.kind());
            stop.cancel();
            tracker.close();
            tokio::time::timeout(Duration::from_secs(5), tracker.wait())
                .await
                .unwrap();
            let reset = client.take_error().unwrap().map(|err| err.kind());
            assert!(said.starts_with("HTTP/1.1 403"), "{said}");
            assert_eq!((shut, reset), (Ok(()), None));
        });
    }

    /// How long `Lingering` over one end of a pipe takes to shut down, on a paused clock, once
    /// `client` has had its end, and what `client` read from it.
    fn lingered(client: impl AsyncFnOnce(&mut tokio::io::DuplexStream)) -> (Duration, Vec<u8>) {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap()
            .block_on(async {
                let (server, mut peer) = tokio::io::duplex(2 * LINGER_BYTES);
                let mut server = Lingering::new(server, LINGER);
                server.write_all(b"answer").await.unwrap();
                client(&mut peer).await;
                let started = tokio::time::Instant::now();
                server.shutdown().await.unwrap();
                let took = started.elapsed();
                let mut read = Vec::new();
                peer.read_to_end(&mut read).await.unwrap();
                (took, read)
            })
    }

    #[test]
    fn lingers_until_the_client_closes_its_half() {
        let (took, read) = lingered(async |peer| {
            peer.write_all(b"{}").await.unwrap();
            peer.shutdown().await.unwrap();
        });
        assert_eq!((took, read.as_slice()), (Duration::ZERO, &b"answer"[..]));
    }

    #[test]
    fn lingers_no_longer_than_its_limit_for_a_client_that_keeps_its_half_open() {
        let (took, read) = lingered(async |peer| peer.write_all(b"{}").await.unwrap());
        assert_eq!((took, read.as_slice()), (LINGER, &b"answer"[..]));
    }

    #[test]
    fn lingers_no_longer_than_its_byte_limit_for_a_client_that_sends_without_end() {
        let (took, _) = lingered(async |peer| {
            peer.write_all(&vec![0; LINGER_BYTES]).await.unwrap();
        });
        assert_eq!(took, Duration::ZERO);
    }

    #[test]
    fn answers_a_request_received_in_time_however_long_its_answer_takes() {
        runtime().block_on(async {
            let (address, _stop, _tracker) = serving(SHORT).await;
            for route in ["held", "later"] {
                let mut stream = TcpStream::connect(address).await.unwrap();
                let request = format!(
                    "POST /{route} HTTP/1.1\r\nhost: x\r\nconnection: close\r\ncontent-length: 3\r\n\r\nabc"
                );
                stream.write_all(request.as_bytes()).await.unwrap();
                let said = read_for(&mut stream, Duration::from_secs(5)).await;
                assert!(said.starts_with("HTTP/1.1 200 OK"), "{route}: {said}");
                assert!(said.ends_with("abc"), "{route}: {said}");
            }
        });
    }

    #[test]
    fn answers_a_request_on_a_listener_without_a_request_limit_however_long_it_takes() {
        runtime().block_on(async {
            let (address, _stop, _tracker) = serving(Limits {
                request: None,
                head: Duration::from_secs(5),
                ..SHORT
            })
            .await;
            let mut slow = TcpStream::connect(address).await.unwrap();
            slow.write_all(b"POST /echo HTTP/1.1\r\nhost: x\r\nconnection: close\r\ncontent-length: 6\r\n\r\nabc")
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(600)).await;
            slow.write_all(b"def").await.unwrap();
            let said = read_for(&mut slow, Duration::from_secs(5)).await;
            assert!(said.starts_with("HTTP/1.1 200 OK"), "{said}");
            assert!(said.ends_with("abcdef"), "{said}");
        });
    }

    #[test]
    fn answers_431_to_a_head_longer_than_its_limit() {
        runtime().block_on(async {
            let (address, _stop, _tracker) = serving(SHORT).await;
            let mut long = TcpStream::connect(address).await.unwrap();
            let padding = "a".repeat(20 * 1024);
            let request = format!("GET / HTTP/1.1\r\nhost: x\r\nx-pad: {padding}\r\n\r\n");
            // The server may answer and close before it has read it all.
            let _ = long.write_all(request.as_bytes()).await;
            let said = read_for(&mut long, Duration::from_secs(5)).await;
            assert!(said.starts_with("HTTP/1.1 431"), "{said}");
        });
    }

    #[test]
    fn serves_no_more_connections_at_once_than_its_limit() {
        runtime().block_on(async {
            let (address, _stop, _tracker) = serving(Limits {
                head: Duration::from_secs(5),
                ..SHORT
            })
            .await;
            let mut first = TcpStream::connect(address).await.unwrap();
            first
                .write_all(b"GET / HTTP/1.1\r\nhost: x\r\n\r\n")
                .await
                .unwrap();
            let mut answer = [0; 15];
            first.read_exact(&mut answer).await.unwrap();
            assert_eq!(&answer, b"HTTP/1.1 200 OK");
            let mut second = TcpStream::connect(address).await.unwrap();
            second.write_all(GET).await.unwrap();
            let while_first_open = read_for(&mut second, Duration::from_millis(500)).await;
            drop(first);
            let after = read_for(&mut second, Duration::from_secs(5)).await;
            assert_eq!(while_first_open, "");
            assert!(after.starts_with("HTTP/1.1 200 OK"), "{after}");
        });
    }

    #[test]
    fn stops_accepting_at_the_stop_says_so_and_lets_an_open_request_finish() {
        runtime().block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let router = Router::new().route("/echo", post(|body: Bytes| async move { body }));
            let stop = CancellationToken::new();
            let tracker = TaskTracker::new();
            let (told, heard) = tokio::sync::oneshot::channel();
            let serving = tracker.spawn(serve_on(
                listener,
                router,
                // Room for another, so the stop finds it waiting on the accept.
                Limits {
                    head: Duration::from_secs(5),
                    request: None,
                    connections: 2,
                    ..SHORT
                },
                stop.clone(),
                tracker.clone(),
                move || {
                    let _ = told.send(());
                },
            ));
            let mut open = TcpStream::connect(address).await.unwrap();
            open.write_all(b"POST /echo HTTP/1.1\r\nhost: x\r\ncontent-length: 6\r\n\r\nabc")
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            stop.cancel();
            let said_so = tokio::time::timeout(Duration::from_secs(5), heard).await;
            assert!(matches!(said_so, Ok(Ok(()))), "{said_so:?}");
            tokio::time::timeout(Duration::from_secs(5), serving)
                .await
                .unwrap()
                .unwrap();
            assert!(TcpStream::connect(address).await.is_err());
            open.write_all(b"def").await.unwrap();
            let said = read_for(&mut open, Duration::from_secs(5)).await;
            assert!(said.ends_with("abcdef"), "{said}");
            tracker.close();
            tokio::time::timeout(Duration::from_secs(5), tracker.wait())
                .await
                .unwrap();
        });
    }

    #[test]
    fn calls_stopped_while_its_socket_still_takes_a_connection() {
        let dir = crate::testing::TempDir::new("stopped-listening");
        let path = dir.path().join("s.sock");
        let mut connected = None;
        runtime().block_on(async {
            let listener = tokio::net::UnixListener::bind(&path).unwrap();
            let stop = CancellationToken::new();
            stop.cancel();
            serve_on(
                listener,
                Router::new(),
                SOCKET,
                stop,
                TaskTracker::new(),
                || connected = Some(std::os::unix::net::UnixStream::connect(&path).map(drop)),
            )
            .await;
        });
        assert!(matches!(connected, Some(Ok(()))), "{connected:?}");
    }

    /// `/peer` answers who is at the other end of its connection, or `none` for no socket kept.
    fn peered() -> Router {
        Router::new().route(
            "/peer",
            get(|peer: Option<Extension<PeerSocket>>| async move {
                let Some(Extension(peer)) = peer else {
                    return "none".to_owned();
                };
                match crate::peer::Peers::default().read(&peer).await {
                    crate::peer::PeerRead::Read(read) => read.pid.as_raw_pid().to_string(),
                    crate::peer::PeerRead::Held(held) => held
                        .iter()
                        .map(|read| read.pid.as_raw_pid().to_string())
                        .collect::<Vec<_>>()
                        .join(" "),
                    other => format!("{other:?}"),
                }
            }),
        )
    }

    async fn peer_said(
        mut stream: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    ) -> String {
        stream
            .write_all(b"GET /peer HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        answer.rsplit("\r\n").next().unwrap_or_default().to_owned()
    }

    #[test]
    fn gives_each_request_its_connections_socket_to_read_the_caller_of_over_unix_and_tcp() {
        let dir = crate::testing::TempDir::new("peered");
        let path = dir.path().join("s.sock");
        runtime().block_on(async {
            let stop = CancellationToken::new();
            let tracker = TaskTracker::new();
            let unix = tokio::net::UnixListener::bind(&path).unwrap();
            let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = tcp.local_addr().unwrap();
            tracker.spawn(serve_on(
                unix,
                peered(),
                SOCKET,
                stop.clone(),
                tracker.clone(),
                || {},
            ));
            tracker.spawn(serve_on(
                tcp,
                peered(),
                HTTP,
                stop.clone(),
                tracker.clone(),
                || {},
            ));
            let unix = tokio::net::UnixStream::connect(&path).await.unwrap();
            let tcp = TcpStream::connect(address).await.unwrap();
            assert_eq!(
                [peer_said(unix).await, peer_said(tcp).await],
                [
                    std::process::id().to_string(),
                    std::process::id().to_string()
                ]
            );
            stop.cancel();
        });
    }

    /// A caller that waited in the backlog while the one place was taken could have handed its
    /// connection on meanwhile: where the kernel names a socket's last user, it isn't read, and is
    /// told to try again, on a connection of its own. One accepted once the backlog was found
    /// empty again is read.
    #[test]
    fn refuses_to_read_a_unix_caller_that_waited_in_the_backlog_while_every_place_was_taken() {
        let dir = crate::testing::TempDir::new("backlogged");
        let path = dir.path().join("s.sock");
        runtime().block_on(async {
            let stop = CancellationToken::new();
            let tracker = TaskTracker::new();
            let unix = tokio::net::UnixListener::bind(&path).unwrap();
            tracker.spawn(serve_on(
                unix,
                peered(),
                Limits {
                    connections: 1,
                    ..SOCKET
                },
                stop.clone(),
                tracker.clone(),
                || {},
            ));
            let mut holding = tokio::net::UnixStream::connect(&path).await.unwrap();
            holding
                .write_all(b"GET /peer HTTP/1.1\r\nhost: x\r\n\r\n")
                .await
                .unwrap();
            let ours = std::process::id().to_string();
            let mut heard = Vec::new();
            while !heard.ends_with(ours.as_bytes()) {
                let mut chunk = [0u8; 512];
                let n = holding.read(&mut chunk).await.unwrap();
                assert_ne!(n, 0, "{}", String::from_utf8_lossy(&heard));
                heard.extend_from_slice(&chunk[..n]);
            }
            let waiting = tokio::net::UnixStream::connect(&path).await.unwrap();
            let waited = tracker.spawn(peer_said(waiting));
            tokio::time::sleep(Duration::from_millis(100)).await;
            drop(holding);
            let waited = waited.await.unwrap();
            // Long enough for the place to come free, and the loop to find the backlog empty.
            tokio::time::sleep(Duration::from_millis(100)).await;
            let fresh = tokio::net::UnixStream::connect(&path).await.unwrap();
            let refused = format!(
                "{:?}",
                crate::peer::PeerRead::Retry(crate::peer::BACKLOGGED.to_owned())
            );
            let backlogged = if bazhen_peer::PINS_CONNECTOR {
                refused
            } else {
                ours.clone()
            };
            assert_eq!([waited, peer_said(fresh).await], [backlogged, ours]);
            stop.cancel();
        });
    }
}
