//! What the daemon's tests share.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::Value;
use tokio::net::{UnixListener, UnixStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

pub(crate) mod stub_harness;

/// What `router` makes of a writer on an empty store of its own, for routes that read the store
/// but need nothing in it, as the guard does to read a caller over `connected`. The router keeps
/// the store's directory until it is dropped.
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
    let sql = format!(
        "CREATE TEMP TRIGGER failing BEFORE INSERT ON events WHEN NEW.type = '{kind}'
         BEGIN SELECT RAISE(ABORT, 'an append this test fails'); END;"
    );
    store
        .run(move |s| s.write(|w| w.connection().execute_batch(&sql)))
        .await
        .unwrap()
        .unwrap();
}

/// `router` as the loopback listener serves it: each request carries its connection's socket, as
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
/// request through as the owner's, as it did a TCP request before TCP connections carried one.
///
/// For the stream harnesses, which serve the socket's router over loopback TCP as a stand-in for
/// the Unix socket and test the streams, not who calls: on TCP the caller is read through `/proc`,
/// which only Linux has, and which a sandbox may answer differently from the socket. The HTTP
/// guard's own tests don't use it: they test what each reading of the caller is let do.
pub(crate) fn without_the_callers_socket(router: axum::Router) -> axum::Router {
    router.layer(axum::middleware::from_fn(
        |mut request: axum::extract::Request, next: axum::middleware::Next| {
            request.extensions_mut().remove::<crate::peer::PeerSocket>();
            next.run(request)
        },
    ))
}

/// `router` as the loopback listener serves a TCP caller from port 1000 to its port 7900.
pub(crate) fn from_port_1000(router: axum::Router) -> axum::Router {
    router.layer(axum::middleware::from_fn(
        |mut request: axum::extract::Request, next: axum::middleware::Next| {
            request
                .extensions_mut()
                .insert(crate::peer::PeerSocket::tcp(
                    Ok(std::net::SocketAddr::from(([127, 0, 0, 1], 1000))),
                    Ok(std::net::SocketAddr::from(([127, 0, 0, 1], 7900))),
                    Ok(None),
                ));
            next.run(request)
        },
    ))
}

/// A directory of the test's own, removed when the test ends, whether or not it passed.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        Self::under(&std::env::temp_dir(), name)
    }

    /// One under `/tmp`, for a socket bound at a long fixed path below it, as Codex's is: macOS's
    /// temp dir alone takes half of the 104 bytes a socket's path can have there.
    pub(crate) fn short(name: &str) -> Self {
        Self::under(Path::new("/tmp"), name)
    }

    fn under(root: &Path, name: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = root.join(format!("bz-daemon-{name}-{}-{n}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A directory left in the temp dir costs nothing a test would see.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// A runtime whose clock moves only as its timers come due, once nothing else can run.
pub(crate) fn paused() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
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
    pub(crate) fn at(socket: &Path) -> Self {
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

/// A server's side of one connection: a WebSocket it accepted.
pub(crate) type Server = WebSocketStream<UnixStream>;

pub(crate) async fn accepted(listener: &UnixListener) -> Server {
    let (stream, _) = listener.accept().await.unwrap();
    tokio_tungstenite::accept_async(stream).await.unwrap()
}

/// The next message the client sent.
pub(crate) async fn heard(server: &mut Server) -> Value {
    loop {
        if let Message::Text(text) = server.next().await.unwrap().unwrap() {
            return serde_json::from_str(text.as_str()).unwrap();
        }
    }
}

pub(crate) async fn say(server: &mut Server, value: Value) {
    server.send(Message::text(value.to_string())).await.unwrap();
}

/// A gate blocking readings wait at until it opens.
#[derive(Default)]
pub(crate) struct Gate {
    open: std::sync::Mutex<bool>,
    opened: std::sync::Condvar,
    pub(crate) started: std::sync::atomic::AtomicUsize,
}

impl Gate {
    pub(crate) fn wait(&self) {
        self.started
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.opened.wait(open).unwrap();
        }
    }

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

    /// Waits until `n` readings have started, letting the runtime's tasks run meanwhile.
    pub(crate) async fn started_by(&self, n: usize) {
        let by = std::time::Instant::now() + Duration::from_secs(10);
        while self.started.load(std::sync::atomic::Ordering::SeqCst) < n {
            assert!(std::time::Instant::now() < by, "{n} readings never started");
            tokio::task::yield_now().await;
            std::thread::sleep(Duration::from_millis(1));
        }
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

/// The roles the work layer ships, by their rules, with short prompts, as a daemon given them by
/// the work layer has them: the core's own tests can't build the work layer.
pub(crate) fn roles() -> crate::roles::Roles {
    roles_with(&[])
}

/// The same, with `added`, roles of keys the work layer doesn't ship, after them.
pub(crate) fn roles_with(added: &[bazhen_protocol::roles::RoleDefinition]) -> crate::roles::Roles {
    use bazhen_protocol::names::Role;
    use bazhen_protocol::roles::{RoleDefinition, RoleSource};
    let role =
        |key: &str, title: &str, grants: &[&str], single: bool, max: Option<u64>| RoleDefinition {
            key: Role::parse(key).unwrap(),
            title: title.to_owned(),
            description: format!("{title}s."),
            grants: grants.iter().map(|g| Role::parse(g).unwrap()).collect(),
            single_per_task: single,
            max_active_tasks: max,
            prompt: format!("Be a {key}."),
            source: RoleSource::Builtin,
        };
    let shipped = [
        role(
            "coordinator",
            "Coordinator",
            &["lead", "worker", "reviewer"],
            true,
            None,
        ),
        role("lead", "Lead", &["worker", "reviewer"], true, None),
        role("worker", "Worker", &[], false, Some(1)),
        role("reviewer", "Reviewer", &[], false, None),
    ];
    let book =
        bazhen_core::roles::RoleBook::new(shipped.into_iter().chain(added.to_vec()).collect());
    let launch = book
        .roles()
        .iter()
        .map(|r| {
            (
                r.key.clone(),
                format!("fleet\n\n## Your role: {}\n\n{}", r.title, r.prompt),
            )
        })
        .collect();
    let now = Arc::new(crate::roles::RolesNow {
        book,
        problems: Vec::new(),
        notices: Vec::new(),
        alone: "fleet".to_owned(),
        launch,
        mail: Box::new(|task, role| {
            format!(
                "## Your role on task {task}: {}\n\n{}",
                role.title, role.prompt
            )
        }),
    });
    crate::roles::Roles::read_by(Arc::new(move || Arc::clone(&now)))
}

/// The wording of one agent's message to another that the work layer ships, as a daemon given it
/// by the work layer words it: the core's own tests can't build the work layer.
pub(crate) fn mail() -> crate::layer::WordMail {
    crate::layer::WordMail::new(|| crate::layer::MailWording::new(word))
}

/// The shipped wording of one agent's message to another, as `mail` gives it.
fn word(mail: &crate::layer::PeerMail<'_>) -> String {
    use bazhen_protocol::text::{literal, quote_note};
    let (from, cwd) = (mail.from, literal(mail.cwd));
    let sender = if mail.name.is_empty() {
        format!("agent {from} ({}, {cwd})", mail.harness)
    } else {
        format!("{} ({from}, {}, {cwd})", mail.name, mail.harness)
    };
    let to = mail.to.map_or_else(String::new, |to| format!(" {to}"));
    format!(
        "From {sender}. If it needs an answer: bazhen agents send {from} \"<answer>\"\n\n\
         Its message{to}, each line quoted:\n{}",
        quote_note(mail.body)
    )
}
