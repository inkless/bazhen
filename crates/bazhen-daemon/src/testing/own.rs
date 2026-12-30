//! What the daemon's own tests share, beyond what `testing` gives every crate's, and those under
//! the names they had before it did, each failing as a panic.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) use bazhen_channel::testing::Server;
use bazhen_channel::testing::{try_accepted, try_heard, try_say};
use serde_json::Value;
use tokio::net::UnixListener;

use super::{Store, TempDir, try_paused, try_runtime};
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

/// Makes every later write to `store` that appends an event of `kind` fail at that append.
pub(crate) async fn failing_appends(store: &crate::writer::Writer, kind: &str) {
    Store::of(store.clone())
        .fail_appends_of(kind)
        .await
        .unwrap();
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

/// A public key of a device that never signs, another each time.
pub(crate) fn a_key() -> [u8; 65] {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let mut key = [0; 65];
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    key[..8].copy_from_slice(&made.to_be_bytes());
    key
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

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        Self::try_new(name).unwrap()
    }

    pub(crate) fn short(name: &str) -> Self {
        Self::try_short(name).unwrap()
    }
}

pub(crate) fn runtime() -> super::Runtime {
    try_runtime().unwrap()
}

pub(crate) fn paused() -> super::Runtime {
    try_paused().unwrap()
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

/// `test` within `limit`, so a test that would wait forever on a reply fails instead.
pub(crate) async fn within<T>(limit: Duration, test: impl Future<Output = T>) -> T {
    tokio::time::timeout(limit, test)
        .await
        .unwrap_or_else(|_| panic!("the test still waits after {limit:?}"))
}

pub(crate) async fn bounded<T>(test: impl Future<Output = T>) -> T {
    within(Duration::from_secs(5), test).await
}

pub(crate) async fn accepted(listener: &UnixListener) -> Server {
    try_accepted(listener).await.unwrap()
}

/// The next message the client sent, once any ask before it for what a thread runs in the
/// background is answered with nothing: one follows every pickup of a thread.
pub(crate) async fn heard(server: &mut Server) -> Value {
    loop {
        let heard = message(server).await;
        if heard["method"] != LEFT_RUNNING {
            return heard;
        }
        runs_nothing(server, &heard).await;
    }
}

const LEFT_RUNNING: &str = "thread/backgroundTerminals/list";

async fn message(server: &mut Server) -> Value {
    try_heard(server).await.unwrap()
}

async fn runs_nothing(server: &mut Server, asked: &Value) {
    let result = serde_json::json!({ "data": [], "nextCursor": null });
    let id = &asked["id"];
    say(server, serde_json::json!({ "id": id, "result": result })).await;
}

/// Answers the client's next message, its ask for what the thread it just picked up runs in the
/// background, with nothing.
pub(crate) async fn left_nothing(server: &mut Server) {
    let asked = message(server).await;
    assert_eq!(asked["method"], LEFT_RUNNING, "{asked}");
    runs_nothing(server, &asked).await;
}

pub(crate) async fn say(server: &mut Server, value: Value) {
    try_say(server, &value).await.unwrap();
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

/// The open items of `agent` that a reader could see before `approvals` held what answers them,
/// while `done` is false: after each step a task on this current-thread runtime takes, a job on
/// the writer, queued behind the one that step waits on, reads them. Waiting on that job blocks
/// the runtime's one thread, so no task takes its next step until the job has read.
pub(crate) async fn seen_unheld(
    store: &crate::writer::Writer,
    approvals: &std::sync::Arc<crate::hooks::approvals::Approvals>,
    agent: &bazhen_protocol::ids::AgentId,
    mut done: impl FnMut() -> bool,
) -> Vec<bazhen_protocol::ids::AttentionId> {
    let start = std::time::Instant::now();
    let mut seen = Vec::new();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "not done by the deadline"
        );
        tokio::task::yield_now().await;
        let (read, unheld) = std::sync::mpsc::channel();
        let (approvals, agent) = (std::sync::Arc::clone(approvals), agent.clone());
        store
            .queue(move |store| {
                let open = store.reads().open_attention(agent.as_str()).unwrap();
                let ids = open.into_iter().map(|item| item.id);
                drop(read.send(ids.filter(|id| !approvals.held(id)).collect::<Vec<_>>()));
            })
            .unwrap();
        for id in unheld.recv().unwrap() {
            if !seen.contains(&id) {
                seen.push(id);
            }
        }
    }
    seen
}

/// The settings in force, an agent's memory nearly full `at`.
pub(crate) fn in_force(at: crate::config::RemindAt) -> crate::in_force::InForce {
    crate::in_force::InForce {
        remind_at: at,
        ..Default::default()
    }
}

/// The same, for an apply to replace.
pub(crate) fn reminding(at: crate::config::RemindAt) -> crate::in_force::Live {
    crate::in_force::Live::new(in_force(at))
}

/// Reminders that send every agent words of their own at each moment, its memory nearly full as
/// `live` says.
pub(crate) fn reminders(live: crate::in_force::Live) -> crate::reminders::Reminders {
    use crate::layer::{MemoryMoment, Reminder, Reminds};
    let words = |moment| {
        let (text, name) = match moment {
            MemoryMoment::NearlyFull => ("write it down", "nearly.md"),
            MemoryMoment::Shortened => ("read it again", "shortened.md"),
        };
        let text = text.to_owned();
        Some(Reminder { text, name })
    };
    crate::reminders::Reminders::new(live, Reminds::new(words))
}

/// What the daemon logs while it is set as the thread's subscriber.
#[derive(Debug, Clone, Default)]
pub(crate) struct Said(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Said {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Said {
    /// Captures what this thread logs until the guard drops, and what the threads of a
    /// `testing` runtime built meanwhile log.
    pub(crate) fn logging(&self) -> tracing::subscriber::DefaultGuard {
        let said = self.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || said.clone())
            .finish();
        tracing::subscriber::set_default(subscriber)
    }

    /// As `logging`, at every level, the most verbose included.
    pub(crate) fn logging_everything(&self) -> tracing::subscriber::DefaultGuard {
        let said = self.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || said.clone())
            .finish();
        tracing::subscriber::set_default(subscriber)
    }

    /// Everything logged so far.
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }

    pub(crate) fn times(&self, text: &str) -> usize {
        String::from_utf8_lossy(&self.0.lock().unwrap())
            .matches(text)
            .count()
    }
}

/// Whether `future` is still waiting after one poll.
pub(crate) async fn waits<F: Future + Unpin>(future: &mut F) -> bool {
    tokio::select! {
        biased;
        _ = future => false,
        () = std::future::ready(()) => true,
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

    use crate::terminals::{Kind, NewTerminal, Recorded};

    /// The incarnation of `terminal_id` at `generation`, as the store records it.
    pub(crate) fn recorded_at(terminal_id: &str, generation: u64) -> Recorded {
        marked_recorded_at(terminal_id, generation, None)
    }

    /// The same, with its holder's `mark` where it has one.
    pub(crate) fn marked_recorded_at(
        terminal_id: &str,
        generation: u64,
        mark: Option<u64>,
    ) -> Recorded {
        try_recorded_at(terminal_id, generation, mark).unwrap()
    }

    /// What a test has the fake's terminals do, or panics where it runs none of that name.
    pub(crate) trait Acts {
        fn spec_of(&self, terminal_id: &str) -> NewTerminal;
        fn run_in_foreground(&self, terminal_id: &str, program: &str);
        /// Its process ends, and the exit is told to every listener.
        fn exit(&self, terminal_id: &str);
        /// Its process ends, told to no one, as one that ended before anything watched it.
        fn exit_unseen(&self, terminal_id: &str);
        /// What ran it ends, told to no one, as a holder that died: its process is gone with it.
        fn gone(&self, terminal_id: &str);
        /// Its process sets its title to `title`, which is told to every listener.
        fn title(&self, terminal_id: &str, title: &str);
        /// The same, told to no one, as one set while events were missed.
        fn title_unseen(&self, terminal_id: &str, title: &str);
        /// A holder runs agent `agent_id` at `terminal_id`, at `generation`, told to no one, as
        /// one a create the daemon never saw answer started.
        fn start_unseen(&self, terminal_id: &str, agent_id: &AgentId, generation: u64);
        /// Its holder is tagged with the harness session `session` its process was started on.
        fn tag_session(&self, terminal_id: &str, session: &str);
        /// A process started outside the daemon runs in it, at the next generation, told to no
        /// one, as one started while the daemon was down.
        fn respawn_unseen(&self, terminal_id: &str) -> u64;
    }

    impl Acts for Fake {
        fn spec_of(&self, terminal_id: &str) -> NewTerminal {
            self.try_spec_of(terminal_id).unwrap()
        }

        fn run_in_foreground(&self, terminal_id: &str, program: &str) {
            self.try_change(terminal_id, |running| {
                running.foreground = Some(program.to_owned());
            })
            .unwrap();
        }

        fn exit(&self, terminal_id: &str) {
            self.try_exit(terminal_id).unwrap();
        }

        fn exit_unseen(&self, terminal_id: &str) {
            self.try_change(terminal_id, |running| running.exited = true)
                .unwrap();
        }

        fn gone(&self, terminal_id: &str) {
            self.try_change(terminal_id, |running| running.gone = true)
                .unwrap();
        }

        fn title(&self, terminal_id: &str, title: &str) {
            self.try_title(terminal_id, title).unwrap();
        }

        fn title_unseen(&self, terminal_id: &str, title: &str) {
            self.try_change(terminal_id, |running| running.title = title.to_owned())
                .unwrap();
        }

        fn start_unseen(&self, terminal_id: &str, agent_id: &AgentId, generation: u64) {
            self.try_start_unseen(terminal_id, agent_id, generation)
                .unwrap();
        }

        fn tag_session(&self, terminal_id: &str, session: &str) {
            self.try_change(terminal_id, |running| {
                if let Kind::Agent {
                    harness_session, ..
                } = &mut running.spec.kind
                {
                    *harness_session = Some(session.to_owned());
                }
            })
            .unwrap();
        }

        fn respawn_unseen(&self, terminal_id: &str) -> u64 {
            let mut generation = 0;
            self.try_change(terminal_id, |running| {
                running.exited = false;
                running.generation += 1;
                running.title.clear();
                generation = running.generation;
            })
            .unwrap();
            generation
        }
    }
}
