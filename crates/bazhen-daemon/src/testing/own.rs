//! What the daemon's own tests share, beyond what `testing` gives every crate's, each failing as a
//! panic.

use std::time::Duration;

use bazhen_agents::testing::{try_paused, try_runtime};

use super::{Runtime, TempDir};
use crate::routes::Shared;

/// What `router` makes of a writer on an empty store of its own, for routes that read the store
/// but need nothing in it, as the guards do to find a caller. The router keeps the store's
/// directory until it is dropped.
pub(crate) fn on_an_empty_store(
    router: impl FnOnce(crate::writer::Writer) -> axum::Router,
) -> axum::Router {
    let dir = TempDir::new("empty-store");
    let path = dir.path().join("bazhen.db");
    let (writer, _thread) =
        crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
    router(writer).layer(axum::Extension(std::sync::Arc::new(dir)))
}

/// `router` as the daemon's socket serves it: each request carries its connection's socket, as
/// `accept` gives it. Here that is one end of a pair this test holds both ends of, so the caller
/// reads as the test's own process, outside every terminal: the human.
pub(crate) fn connected(router: axum::Router) -> axum::Router {
    let ends = std::sync::Arc::new(std::os::unix::net::UnixStream::pair().unwrap());
    router.layer(axum::middleware::from_fn(
        move |mut request: axum::extract::Request, next: axum::middleware::Next| {
            request
                .extensions_mut()
                .insert(crate::peer::PeerSocket::accepted_now(
                    std::os::fd::AsFd::as_fd(&ends.0),
                ));
            next.run(request)
        },
    ))
}

/// `router` with each request's `PeerSocket` taken off, so the guard reads no caller and lets the
/// request through as the owner's, as over TCP, where no connection carries one.
///
/// For the stream harnesses, which serve the socket's router over loopback TCP as a stand-in for
/// the Unix socket and test the streams, not who calls.
pub(crate) fn without_the_callers_socket(router: axum::Router) -> axum::Router {
    router.layer(axum::middleware::from_fn(
        |mut request: axum::extract::Request, next: axum::middleware::Next| {
            request.extensions_mut().remove::<crate::peer::PeerSocket>();
            next.run(request)
        },
    ))
}

/// The web port's router that `router` makes of `shared`, as the desktop app's window asks it: a
/// request that shows no pass is given one to show. The app's device is made with no event, so the
/// store's log stays as it was.
pub(crate) fn let_in(shared: Shared, router: impl FnOnce(Shared) -> axum::Router) -> axum::Router {
    let store = shared.store.clone();
    // On a thread of its own: a test may call this from inside its runtime.
    let made = std::thread::spawn(move || {
        runtime().block_on(store.run(bazhen_store::Store::desktop_device))
    });
    let device = made.join().unwrap().unwrap().unwrap();
    let pass = crate::paired::give(&shared, device, None).unwrap().pass;
    let shown = axum::http::HeaderValue::from_str(&format!("Bearer {pass}")).unwrap();
    router(shared).layer(axum::middleware::from_fn(
        move |mut request: axum::extract::Request, next: axum::middleware::Next| {
            let headers = request.headers_mut();
            if !headers.contains_key("authorization") {
                headers.insert("authorization", shown.clone());
            }
            next.run(request)
        },
    ))
}

/// Makes a directory of the test's own, or panics.
pub(crate) trait Made {
    fn new(name: &str) -> Self;
    fn short(name: &str) -> Self;
}

impl Made for TempDir {
    fn new(name: &str) -> Self {
        Self::try_new(name).unwrap()
    }

    fn short(name: &str) -> Self {
        Self::try_short(name).unwrap()
    }
}

pub(crate) fn runtime() -> Runtime {
    try_runtime().unwrap()
}

pub(crate) fn paused() -> Runtime {
    try_paused().unwrap()
}

/// `test` within `limit`, so a test that would wait forever on a reply fails instead.
pub(crate) async fn within<T>(limit: Duration, test: impl Future<Output = T>) -> T {
    tokio::time::timeout(limit, test)
        .await
        .unwrap_or_else(|_| panic!("the test still waits after {limit:?}"))
}

pub(crate) async fn bounded<T>(test: impl Future<Output = T>) -> T {
    within(Duration::from_secs(5), test).await
}

/// Makes a browser, or panics.
pub(crate) trait New {
    fn new() -> Self;
}

impl New for super::Browser {
    fn new() -> Self {
        Self::try_new().unwrap()
    }
}

/// A listener at a socket that never accepts, its one-place backlog taken by a connection of its
/// own, so a connect there waits as it would on a daemon stuck with a full backlog. Linux only:
/// macOS refuses such a connect, as it does one to a socket nothing listens on.
#[cfg(target_os = "linux")]
pub(crate) struct FullBacklog {
    _listener: std::os::unix::net::UnixListener,
    _queued: std::os::unix::net::UnixStream,
}

#[cfg(target_os = "linux")]
impl FullBacklog {
    pub(crate) fn at(socket: &std::path::Path) -> Self {
        let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
        // Linux takes a second listen as the backlog's new length.
        rustix::net::listen(&listener, 0).unwrap();
        Self {
            _listener: listener,
            _queued: std::os::unix::net::UnixStream::connect(socket).unwrap(),
        }
    }
}

/// A gate blocking readings wait at until it opens.
#[derive(Default)]
pub(crate) struct Gate {
    open: std::sync::Mutex<bool>,
    opened: std::sync::Condvar,
    pub(crate) started: std::sync::atomic::AtomicUsize,
}

impl Gate {
    /// Waits until the gate opens or `limit` passes, so a reading the test never lets through
    /// still ends; whether it opened.
    pub(crate) fn wait_for(&self, limit: Duration) -> bool {
        self.started
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let open = self.open.lock().unwrap();
        let (open, _) = self
            .opened
            .wait_timeout_while(open, limit, |open| !*open)
            .unwrap();
        *open
    }

    pub(crate) fn open(&self) {
        *self
            .open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        self.opened.notify_all();
    }
}

/// Opens its gate when dropped, so a test that fails with readings still waiting ends.
pub(crate) struct Opens(pub(crate) std::sync::Arc<Gate>);

impl Drop for Opens {
    fn drop(&mut self) {
        self.0.open();
    }
}

/// The shells of the tests of what serves them, each failure a panic.
pub(crate) mod shells {
    use bazhen_protocol::shells::{TerminalState, TuiTheme};
    pub(crate) use bazhen_terminals::shells::testing::{
        Harness, beside, choosing, integration, opening,
    };

    use crate::shells::integration::Integration;

    pub(crate) fn setup(max: u64) -> Harness {
        setup_with(max, None)
    }

    /// The same, with new shells told to report with `integration`.
    pub(crate) fn setup_with(max: u64, integration: Option<Integration>) -> Harness {
        Harness::try_new(max, integration).unwrap()
    }

    pub(crate) async fn lost_shell(h: &Harness, line: Option<&str>) -> (String, String) {
        h.try_lost_reporting(line).await.unwrap()
    }

    /// What a test asks of the shells it drives, or panics.
    pub(crate) trait Asked {
        fn token_of(&self, id: &str) -> Option<String>;
        fn state_of(&self, id: &str) -> Option<TerminalState>;
        fn last_command(&self, id: &str) -> Option<String>;
        async fn lost(&self, theme: TuiTheme) -> String;
        async fn opening_unanswered(&self) -> String;
    }

    impl Asked for Harness {
        fn token_of(&self, id: &str) -> Option<String> {
            self.try_token_of(id).unwrap()
        }

        fn state_of(&self, id: &str) -> Option<TerminalState> {
            self.try_shell(id).unwrap().map(|found| found.state)
        }

        fn last_command(&self, id: &str) -> Option<String> {
            self.try_last_command(id).unwrap()
        }

        async fn lost(&self, theme: TuiTheme) -> String {
            self.try_lost(theme).await.unwrap()
        }

        async fn opening_unanswered(&self) -> String {
            self.try_opening_unanswered().await.unwrap()
        }
    }
}

/// The fake terminals of the daemon's tests, each mistake of a test's a panic.
pub(crate) mod fake {
    use bazhen_protocol::ids::AgentId;
    use bazhen_terminals::terminals::fake::{Fake, try_recorded_at};

    /// The incarnation of `terminal_id` at `generation`, as the store records it.
    pub(crate) fn recorded_at(terminal_id: &str, generation: u64) -> crate::terminals::Recorded {
        try_recorded_at(terminal_id, generation, None).unwrap()
    }

    /// What a test has the fake's terminals do, or panics where it runs none of that name.
    pub(crate) trait Acts {
        fn run_in_foreground(&self, terminal_id: &str, program: &str);
        fn exit(&self, terminal_id: &str);
        fn gone(&self, terminal_id: &str);
        fn start_unseen(&self, terminal_id: &str, agent_id: &AgentId, generation: u64);
    }

    impl Acts for Fake {
        fn run_in_foreground(&self, terminal_id: &str, program: &str) {
            self.try_change(terminal_id, |running| {
                running.foreground = Some(program.to_owned());
            })
            .unwrap();
        }

        fn exit(&self, terminal_id: &str) {
            self.try_exit(terminal_id).unwrap();
        }

        fn gone(&self, terminal_id: &str) {
            self.try_change(terminal_id, |running| running.gone = true)
                .unwrap();
        }

        fn start_unseen(&self, terminal_id: &str, agent_id: &AgentId, generation: u64) {
            self.try_start_unseen(terminal_id, agent_id, generation)
                .unwrap();
        }
    }
}
