//! What this crate's tests share: temporary directories and a runtime.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::future::{Either, select};

/// A wait no test should reach: a test still waiting then fails rather than hangs.
const STUCK: Duration = Duration::from_secs(60);

pub(crate) fn me() -> u32 {
    rustix::process::getuid().as_raw()
}

/// A directory of the test's own under `/tmp`, short enough for a socket in it to bind, mode 0700,
/// removed when the test ends, whether or not it passed.
#[derive(Debug)]
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = PathBuf::from(format!(
            "/tmp/bz-rh-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What `tracing` wrote while `body` ran, on this thread: a few lines, which a pipe's buffer holds.
#[cfg(target_os = "macos")]
pub(crate) fn logged(body: impl FnOnce()) -> String {
    use std::io::Read as _;
    let (mut reader, writer) = std::io::pipe().unwrap();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.try_clone().unwrap())
        .with_ansi(false)
        .finish();
    // The subscriber, and with it the last of the pipe's writers, is dropped as this returns.
    tracing::subscriber::with_default(subscriber, body);
    let mut log = String::new();
    reader.read_to_string(&mut log).unwrap();
    log
}

/// Runs `future` on a runtime of its own, failing the test once it has waited `STUCK`.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async { tokio::time::timeout(STUCK, future).await })
        .expect("the test waited on something that never came")
}

/// Runs `test` as `block_on` does, with the clock paused, moving a millisecond at a time once
/// nothing else can run: the sockets have their turns at each step, and no wait, the test's or the
/// runtime's, is a real one, so how busy the host is changes nothing the test sees.
pub(crate) fn block_on_paused<F: Future>(test: F) -> F::Output {
    block_on(async {
        tokio::time::pause();
        let ticking = async {
            loop {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        match select(pin!(test), pin!(ticking)).await {
            Either::Left((done, _)) => done,
            Either::Right(_) => panic!("the clock stopped"),
        }
    })
}

/// Connections queued at the listener at `path` until it takes no more, as a stopped holder's
/// queue fills once enough looks have queued theirs; each is held open until the result drops. A
/// holder's queue is `somaxconn` long, so the soft limit on descriptors is raised to the hard one.
#[cfg(target_os = "linux")]
pub(crate) async fn queue_filled(path: &Path) -> Vec<std::os::unix::net::UnixStream> {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    let limit = getrlimit(Resource::Nofile);
    setrlimit(
        Resource::Nofile,
        Rlimit {
            current: limit.maximum,
            maximum: limit.maximum,
        },
    )
    .unwrap();
    let mut queued = Vec::new();
    loop {
        match tokio::net::UnixStream::connect(path).await {
            Ok(stream) => queued.push(stream.into_std().unwrap()),
            Err(full) if full.kind() == std::io::ErrorKind::WouldBlock => return queued,
            Err(other) => panic!("connecting to {}: {other}", path.display()),
        }
        assert!(queued.len() <= 1 << 16, "the queue never filled");
    }
}
