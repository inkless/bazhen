//! What the settings' own tests share.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bazhen_harness::{HarnessDeps, Harnesses, ServerId, production, through};

use crate::config::NamedLaunchers;

/// A directory of the test's own, removed when the test ends, whether or not it passed.
#[derive(Debug)]
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let own = format!("bz-config-{name}-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(own);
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

/// A runtime whose every thread, its blocking ones included, logs where the calling thread does
/// now: a thread's own subscriber isn't its children's.
fn logging_as_here() -> tokio::runtime::Builder {
    let here = tracing::dispatcher::get_default(Clone::clone);
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    runtime.enable_all().on_thread_start(move || {
        // Dropping the guard would end the logging at once; the thread is this runtime's alone.
        std::mem::forget(tracing::dispatcher::set_default(&here));
    });
    runtime
}

pub(crate) fn runtime() -> tokio::runtime::Runtime {
    logging_as_here().build().unwrap()
}

/// A runtime whose clock moves only as its timers come due, once nothing else can run.
pub(crate) fn paused() -> tokio::runtime::Runtime {
    logging_as_here().start_paused(true).build().unwrap()
}

/// What is logged while it is set as the thread's subscriber.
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
    /// Captures what this thread logs until the guard drops, and what the threads of a `runtime`
    /// built meanwhile log.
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

    pub(crate) fn times(&self, text: &str) -> usize {
        self.text().matches(text).count()
    }

    /// Everything logged so far.
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

/// The harnesses, over a world that holds nothing.
pub(crate) fn harnesses_for_test() -> Harnesses {
    production(deps())
}

/// The same, and one more for each of `launchers` whose command starts a server.
pub(crate) fn harnesses_with(launchers: &NamedLaunchers) -> Harnesses {
    let read = |(name, entry)| Some((name, Result::as_ref(entry).ok()?));
    let entries = launchers.named.iter().filter_map(read);
    entries.fold(harnesses_for_test(), |served, (name, launcher)| {
        let command = launcher.command.clone();
        match through(&deps(), launcher.tool, name.clone(), command) {
            Some(harness) => served.and(ServerId::of(launcher.tool, Some(name.clone())), harness),
            None => served,
        }
    })
}

fn deps() -> HarnessDeps {
    HarnessDeps {
        new_session_id: Box::new(|| "session-1".to_owned()),
        hook_command: "exec '/hook'".to_owned(),
        daemon_env: Box::new(|_| None),
        user_env: Box::new(|_| None),
        home: "/home/u".to_owned(),
        read_file: Box::new(|_| None),
        scan_transcript: Box::new(|_, _| false),
        scan_transcript_back: Box::new(|_, _| false),
        list_dir: Box::new(|_| Vec::new()),
        now_ms: Box::new(|| 0),
        daemon_socket: "/run/b.sock".to_owned(),
        real_path: Arc::new(|_| None),
        agent_cli: None,
    }
}
