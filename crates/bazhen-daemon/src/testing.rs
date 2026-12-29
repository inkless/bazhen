//! What a test of the daemon, or of a layer the daemon serves, builds the daemon's parts from: a
//! directory of its own, a runtime, a store on its writer thread, and the socket's router with a
//! layer's routes mounted. Compiled only under the `testing` feature, which this crate's own test
//! builds turn on and a shipped build never does, so each part fails as an error, not a panic:
//! a test unwraps it.

use std::path::{Path, PathBuf};

use crate::layer::Routes;
use crate::routes::{Shared, Stop};
use crate::writer::{Thread, Writer};

mod daemon;
#[cfg(test)]
mod own;
mod shipped;
pub(crate) mod stub_harness;
mod views_read;
mod views_socket;

pub use bazhen_access::testing::Browser;
#[cfg(test)]
pub(crate) use bazhen_config::testing::Echo;
pub use daemon::{Daemon, HeldCreates, pull, taking};
#[cfg(test)]
pub(crate) use own::*;
pub(crate) use shipped::told;
pub use stub_harness::StubHarness;
pub use views_read::ViewRead;
pub use views_socket::ViewsSocket;

/// The caller the caller guard would find for a request from `agent`, the human for `None`, as a
/// layer's test calls its routes as: only a test makes one so.
#[must_use]
pub const fn caller(agent: Option<bazhen_protocol::ids::AgentId>) -> crate::callers::Caller {
    crate::callers::Caller(agent)
}

/// What a start makes of `layers` once its store is open, on a store of their own: their routes,
/// the kinds of wait they serve, what an agent is told and what words agents' mail, with no
/// configuration written. Answers why the daemon won't start with them, if it won't.
///
/// # Errors
///
/// The store unopened, or the start refused, in the line the daemon says.
pub fn try_start_layers(layers: &[crate::layer::Layer]) -> Result<(), Failed> {
    let dir = TempDir::try_new("start-layers")?;
    let path = dir.path().join("bazhen.db");
    let segments: Vec<_> = layers.iter().map(crate::layer::Layer::segment).collect();
    let opened = bazhen_store::Store::open_layered(&path, &segments)?;
    let (store, thread) = crate::writer::start(opened, &path)?;
    let [config, served] = ["config", "served"].map(|name| dir.path().join(name));
    let brought = crate::serve::brought(layers, &store, &config, &served);
    drop(store);
    thread.finish();
    brought
        .map(drop)
        .map_err(|refused| refused.to_string().into())
}

/// Why a part couldn't be built, or a store's job couldn't run.
pub type Failed = Box<dyn std::error::Error + Send + Sync>;

/// A directory of the test's own, removed when the test ends, whether or not it passed.
#[derive(Debug)]
pub struct TempDir(PathBuf);

impl TempDir {
    /// # Errors
    ///
    /// Making the directory.
    pub fn try_new(name: &str) -> Result<Self, Failed> {
        Self::under(&std::env::temp_dir(), name)
    }

    /// One in memory where the system has a folder there, for a test whose many writes each wait for
    /// a disk otherwise, up to 0.1 s on a busy one.
    ///
    /// # Errors
    ///
    /// Making the directory.
    pub fn try_in_memory(name: &str) -> Result<Self, Failed> {
        let memory = Path::new("/dev/shm");
        if memory.is_dir() {
            return Self::under(memory, name);
        }
        Self::try_new(name)
    }

    /// One under `/tmp`, for a socket bound at a long fixed path below it, as Codex's is: macOS's
    /// temp dir alone takes half of the 104 bytes a socket's path can have there.
    ///
    /// # Errors
    ///
    /// Making the directory.
    pub fn try_short(name: &str) -> Result<Self, Failed> {
        Self::under(Path::new("/tmp"), name)
    }

    fn under(root: &Path, name: &str) -> Result<Self, Failed> {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        loop {
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = root.join(format!("bz-daemon-{name}-{}-{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                // Left by a test that was killed, in a process of the same number.
                Err(taken) if taken.kind() == std::io::ErrorKind::AlreadyExists => {}
                made => {
                    made?;
                    return Ok(Self(dir));
                }
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A directory left in the temp dir costs nothing a test would see.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Has each thread `runtime` starts, its blocking ones included, log where the calling thread does
/// now: a thread's own subscriber isn't its children's.
fn logging_as_here(runtime: &mut tokio::runtime::Builder) -> &mut tokio::runtime::Builder {
    let here = tracing::dispatcher::get_default(Clone::clone);
    runtime.on_thread_start(move || {
        // Dropping the guard would end the logging at once; the thread is this runtime's alone.
        std::mem::forget(tracing::dispatcher::set_default(&here));
    })
}

/// The runtime a test runs on: tokio's, with a [`block_on`](Self::block_on) that is compiled once
/// for each type of answer. tokio's own is compiled, the poll loop with it, for each future it is
/// given: with one in most tests, that was a fifth of this crate's test binary, and a fifth of the
/// memory its rustc took (docs/standards/rust.md § Build profiles).
#[derive(Debug)]
pub struct Runtime(tokio::runtime::Runtime);

impl Runtime {
    /// Runs `future` to its end, as tokio's does.
    pub fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        let future: std::pin::Pin<Box<dyn Future<Output = T> + '_>> = Box::pin(future);
        self.0.block_on(future)
    }
}

impl std::ops::Deref for Runtime {
    type Target = tokio::runtime::Runtime;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<tokio::runtime::Runtime> for Runtime {
    fn from(runtime: tokio::runtime::Runtime) -> Self {
        Self(runtime)
    }
}

/// # Errors
///
/// Building the runtime.
pub fn try_runtime() -> Result<Runtime, Failed> {
    Ok(Runtime(
        logging_as_here(&mut tokio::runtime::Builder::new_current_thread())
            .enable_all()
            .build()?,
    ))
}

/// A runtime whose clock moves only as its timers come due, once nothing else can run.
///
/// # Errors
///
/// Building the runtime.
pub fn try_paused() -> Result<Runtime, Failed> {
    Ok(Runtime(
        logging_as_here(&mut tokio::runtime::Builder::new_current_thread())
            .enable_all()
            .start_paused(true)
            .build()?,
    ))
}

/// The daemon's store, as its writer thread serves it.
#[derive(Debug, Clone)]
pub struct Store(Writer);

impl Store {
    pub(crate) fn of(writer: Writer) -> Self {
        Self(writer)
    }

    /// Runs `job` on the writer thread, and answers what it gave once its commit is announced.
    ///
    /// # Errors
    ///
    /// The writer thread has finished.
    pub async fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut bazhen_store::Store) -> T + Send + 'static,
    ) -> Result<T, Failed> {
        self.0
            .run(job)
            .await
            .map_err(|_| Failed::from("the store's writer thread has finished"))
    }

    /// Makes every later write that appends an event of `kind` fail at that append, by a trigger
    /// named after the kind: once per kind on a store.
    ///
    /// # Errors
    ///
    /// `kind` isn't an event type's name, of lowercase letters, digits, dots and underscores; the
    /// store already fails it; or the writer thread has finished.
    pub async fn fail_appends_of(&self, kind: &str) -> Result<(), Failed> {
        let named = !kind.is_empty()
            && kind
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_');
        if !named {
            return Err(format!("{kind:?} isn't an event type's name").into());
        }
        let sql = format!(
            "CREATE TEMP TRIGGER \"failing {kind}\" BEFORE INSERT ON events WHEN NEW.type = '{kind}'
             BEGIN SELECT RAISE(ABORT, 'an append this test fails'); END;"
        );
        self.run(move |s| s.write(|w| w.connection().execute_batch(&sql)))
            .await??;
        Ok(())
    }
}

/// The daemon's core on an empty store of its own, serving no agent, shell or terminal: what a
/// layer's routes need to be called through the socket's router.
pub struct Core {
    shared: Shared,
    thread: Option<Thread>,
    _dir: TempDir,
}

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core").finish_non_exhaustive()
    }
}

impl Core {
    /// # Errors
    ///
    /// Making its directory, or opening the store or its writer thread.
    pub fn try_new(name: &str) -> Result<Self, Failed> {
        let dir = TempDir::try_new(name)?;
        let path = dir.path().join("bazhen.db");
        let (writer, thread) = crate::writer::start(bazhen_store::Store::open(&path)?, &path)?;
        Ok(Self {
            shared: Shared::new(&"f".repeat(64), Stop::default(), writer),
            thread: Some(thread),
            _dir: dir,
        })
    }

    pub fn store(&self) -> Store {
        Store::of(self.shared.store.clone())
    }

    /// The socket's router, `layers` mounted beside the core's routes, behind the same guard. A
    /// request that carries no socket is the human's.
    pub fn socket_router(&self, layers: Routes) -> axum::Router {
        crate::routes::socket_router_with(self.shared.clone(), layers)
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bazhen_peer::Refused;
    use tower::ServiceExt as _;

    use super::*;
    use crate::peer::Peers;
    use crate::shells::tests::Said;

    /// How often the caller guard's warning of a caller it can't read, which it logs from a
    /// blocking thread, is captured on the runtime `build` makes.
    fn refusals_captured(build: fn() -> Result<Runtime, Failed>) -> usize {
        let said = Said::default();
        let _logging = said.logging();
        let router = on_an_empty_store(|store| {
            let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store);
            shared.peers = Peers::with(Duration::from_secs(5), |_, _| Err(Refused::Endless));
            connected(crate::routes::socket_router(shared))
        });
        let request = axum::http::Request::get("/v1/state")
            .body(axum::body::Body::empty())
            .unwrap();
        let answer = build().unwrap().block_on(router.oneshot(request)).unwrap();
        assert_eq!(answer.status(), axum::http::StatusCode::FORBIDDEN);
        said.times("refused a caller: the caller's process can't be read for sure")
    }

    #[test]
    fn makes_a_directory_of_its_own_beside_those_a_process_of_its_number_left() {
        let root = TempDir::try_new("root").unwrap();
        let left: Vec<PathBuf> = (0..100)
            .map(|n| format!("bz-daemon-taken-{}-{n}", std::process::id()))
            .map(|name| root.path().join(name))
            .collect();
        for dir in &left {
            std::fs::create_dir(dir).unwrap();
        }
        let made = TempDir::under(root.path(), "taken").unwrap();
        assert!(made.path().is_dir() && !left.contains(&made.0), "{made:?}");
        drop(made);
        assert!(left.iter().all(|dir| dir.is_dir()));
    }

    #[test]
    fn captures_what_the_daemon_logs_from_a_blocking_thread_on_either_runtime() {
        assert_eq!(
            [
                refusals_captured(try_runtime),
                refusals_captured(try_paused)
            ],
            [1, 1]
        );
    }
}
