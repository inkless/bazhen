//! The store's one writing connection, on a thread of its own: routes send it work and await the
//! answer, and every commit that adds an event wakes whoever waits for new ones. Reads open
//! connections of their own, so none waits behind a write.

use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

use bazhen_protocol::ids::HostId;
use bazhen_store::{Kinds, Owner, Reader, Store};
use tokio::sync::{oneshot, watch};

/// A job, which answers what to send whoever asked once the commit it made is announced.
type Job = Box<dyn FnOnce(&mut Store) -> Reply + Send>;
type Reply = Box<dyn FnOnce() + Send>;

enum Work {
    Job(Job),
    Close,
}

/// The store has closed: the daemon is stopping.
#[derive(Debug, thiserror::Error)]
#[error("the store has closed")]
pub(crate) struct Closed;

/// A handle on the writer thread, cloned into whatever writes.
#[derive(Debug, Clone)]
pub(crate) struct Writer {
    work: mpsc::Sender<Work>,
    committed: watch::Receiver<u64>,
    path: PathBuf,
    /// The file the store's connection opened at `path`, which it holds open whatever comes to be
    /// at `path` after; none for a writer that never opened one.
    file: Option<FileId>,
    /// The epoch of the store's event log, drawn at random as the store was made, so another store
    /// has another; none for a writer that never opened one.
    epoch: Option<String>,
    /// Which daemon the store makes this; none for a writer that never opened one.
    host: Option<HostId>,
    /// What each layer the store opened with owns, by the layer's name.
    owners: Arc<[(&'static str, Owner)]>,
    /// The event types the store's events may have, the core's and its layers'.
    kinds: Arc<Kinds>,
    /// The jobs sent so far, for tests that pin how many a step costs.
    #[cfg(feature = "testing")]
    sent: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

/// A file, by the device it is on and its inode there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileId {
    dev: u64,
    ino: u64,
}

impl FileId {
    fn at(path: &Path) -> std::io::Result<Self> {
        let metadata = std::fs::metadata(path)?;
        Ok(Self {
            dev: metadata.dev(),
            ino: metadata.ino(),
        })
    }
}

/// The writer thread, joined once the daemon has stopped serving.
#[derive(Debug)]
pub(crate) struct Thread {
    work: mpsc::Sender<Work>,
    thread: JoinHandle<()>,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Job(_) => "Job",
            Self::Close => "Close",
        })
    }
}

/// Moves `store`, opened at `path`, onto a thread of its own.
///
/// # Errors
///
/// The OS's, when it can't start a thread, or `SQLite`'s reading the newest event.
pub(crate) fn start(store: Store, path: &Path) -> std::io::Result<(Writer, Thread)> {
    let newest = store
        .reads()
        .latest_event_id()
        .map_err(std::io::Error::other)?;
    let file = Some(FileId::at(path)?);
    let epoch = Some(store.reads().epoch().map_err(std::io::Error::other)?);
    let host = store.host_id().cloned();
    let owners = store.owners().collect();
    let kinds = store.kinds();
    let (committed_tx, committed) = watch::channel(newest);
    let (work, jobs) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("store-writer".to_owned())
        .spawn(move || own(store, &jobs, &committed_tx))?;
    Ok((
        Writer {
            work: work.clone(),
            committed,
            path: path.to_owned(),
            file,
            epoch,
            host,
            owners,
            kinds,
            #[cfg(feature = "testing")]
            sent: std::sync::Arc::default(),
        },
        Thread { work, thread },
    ))
}

/// Runs each job in turn, then says what was committed, before the job's answer goes out, so
/// whoever is answered can't see the newest id behind its own event. The id moves only when a
/// job's transaction added an event and committed it.
fn own(mut store: Store, jobs: &mpsc::Receiver<Work>, committed: &watch::Sender<u64>) {
    for work in jobs {
        let Work::Job(job) = work else { return };
        let reply = job(&mut store);
        match store.reads().latest_event_id() {
            Ok(id) => {
                committed.send_if_modified(|seen| std::mem::replace(seen, id) != id);
            }
            Err(err) => tracing::error!("bazhen: can't read the newest event: {err}"),
        }
        reply();
    }
}

impl Writer {
    /// Runs `job` on the writing connection and answers what it answered.
    ///
    /// # Errors
    ///
    /// [`Closed`] once the daemon has closed the store.
    pub(crate) async fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Store) -> T + Send + 'static,
    ) -> Result<T, Closed> {
        let (answer, answered) = oneshot::channel();
        let job: Job = Box::new(move |store| {
            let out = job(store);
            Box::new(move || {
                // Whoever asked may have gone; the job ran all the same.
                let _ = answer.send(out);
            })
        });
        self.send(job)?;
        answered.await.map_err(|_| Closed)
    }

    /// Queues `job` on the writing connection at once, without waiting for it, so what is
    /// queued from code that can't wait runs in the order it was queued, ahead of anything
    /// queued after it.
    ///
    /// # Errors
    ///
    /// [`Closed`] once the daemon has closed the store.
    pub(crate) fn queue(
        &self,
        job: impl FnOnce(&mut Store) + Send + 'static,
    ) -> Result<(), Closed> {
        let job: Job = Box::new(move |store| {
            job(store);
            Box::new(|| {})
        });
        self.send(job)
    }

    fn send(&self, job: Job) -> Result<(), Closed> {
        #[cfg(feature = "testing")]
        self.sent.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.work.send(Work::Job(job)).map_err(|_| Closed)
    }

    /// Which daemon the store makes this.
    pub(crate) fn host(&self) -> Option<&HostId> {
        self.host.as_ref()
    }

    /// The id of the newest event committed, changing as each commit adds one.
    pub(crate) fn committed(&self) -> watch::Receiver<u64> {
        self.committed.clone()
    }

    /// A read-only connection of its own, refused unless it reads the store itself, before any of
    /// its rows are read: the file at the store's path is the one the writer opened
    /// ([`Writer::holds_its_path`]), the file it opened is of the store's event log, by its epoch,
    /// and it holds every event the writer has said it committed.
    /// Each read the daemon answers from is the store's, then, never another file's: a new store
    /// made at the path knows none of its terminals, devices or tasks, and an older copy put there
    /// knows a device since revoked.
    ///
    /// A file can be taken for the writer's and still not be the store: one put at the path as the
    /// daemon starts, after the store opened and before the writer recorded which file is at the
    /// path. Another store has another epoch; an older copy of the store, restored then, has its
    /// epoch, and fewer events. Both are read from the file the reader opened, so one swapped in
    /// only while it opens is caught too. Every row a route reads is written with an
    /// event, or after one, so a file holding every committed event holds them; a write that adds
    /// no event, as an agent's token noted, isn't caught. The writer's newest commit is read before
    /// the reader opens, so a commit made meanwhile can't make a reader that holds the store read
    /// as older.
    ///
    /// The store's write-ahead log and its index removed under the daemon don't make a reader read
    /// older: the daemon's readers share the writer's index of the log, so one opened since fails.
    /// A log put beside the store's file in place of its own isn't told apart.
    ///
    /// A reader is checked as it opens: one kept for later reads, as a stream's, stays on the file
    /// it opened, the store's.
    ///
    /// It costs the open two reads of the path's metadata, one of the epoch's single row, and one
    /// of the newest event's id, by its key.
    ///
    /// # Errors
    ///
    /// `SQLite`'s where it can't open one, and `SQLITE_CANTOPEN`, carrying why, where the one it
    /// opens doesn't read the store.
    pub(crate) fn reader(&self) -> rusqlite::Result<Reader> {
        let committed = *self.committed.borrow();
        let reader = Reader::open(&self.path)?;
        self.holds_its_path().map_err(not_the_store)?;
        if Some(reader.reads().epoch()?) != self.epoch {
            return Err(not_the_store(
                "the file at the store's path is another store, taken for the store's own as the \
                 daemon started"
                    .to_owned(),
            ));
        }
        let newest = reader.reads().latest_event_id()?;
        if newest < committed {
            return Err(not_the_store(format!(
                "the file at the store's path reads older than the store: its newest event is \
                 {newest}, yet the store committed {committed}, as when an older copy was put at \
                 the path"
            )));
        }
        Ok(reader)
    }

    /// Why a connection of its own can't be opened and read, as when the store's files were
    /// removed from under the daemon, or reads a file that isn't the store's, as when a new store
    /// was made at its path since; none when one can. It blocks on the open.
    pub(crate) fn unreadable(&self) -> Option<String> {
        self.reader().err().map(|err| err.to_string())
    }

    /// Whether the file at the store's path is still the one the store's connection opened, as a
    /// reader opened at the path since must have read for its rows to be the store's. Removed and
    /// made again, by a second daemon, a reinstall or a user, the path holds a new store, which
    /// opens and reads without error, and knows none of the live terminals.
    ///
    /// The file is told by its device and inode. A reader of the store reads it once it has opened
    /// and before its reads ([`Writer::reader`]), and the guard again after them, so
    /// a file swapped in during them is refused too. Sound, since the writer holds its file open
    /// even once it is unlinked, so its inode can't be given to a new file on the same device. A
    /// file swapped in before a reader opens and back before this check is caught by what the
    /// reader then reads of it, its epoch and its newest event, unless it is a copy of the store
    /// holding every event; swapping files there takes write access to the store's directory,
    /// which already lets anyone rewrite the store itself.
    ///
    /// # Errors
    ///
    /// Why the file at the path isn't the store's, or can't be told to be.
    pub(crate) fn holds_its_path(&self) -> Result<(), String> {
        let at = FileId::at(&self.path)
            .map_err(|err| format!("the store's path can't be read: {err}"))?;
        if self.file == Some(at) {
            Ok(())
        } else {
            Err(
                "the file at the store's path isn't the one the daemon opened, as when the store \
                 was removed and made again"
                    .to_owned(),
            )
        }
    }

    /// The event types the store's events may have, the core's and its layers'.
    pub(crate) fn kinds(&self) -> Arc<Kinds> {
        Arc::clone(&self.kinds)
    }

    /// What the layer named `layer` owns, if the store opened with it.
    pub(crate) fn owner(&self, layer: &str) -> Option<Owner> {
        self.owners
            .iter()
            .find(|(name, _)| *name == layer)
            .map(|(_, owner)| *owner)
    }
}

/// A reader refused for `why`, as `SQLite` refuses a file it can't open, so every caller handles
/// it as it does any reader that won't open.
fn not_the_store(why: String) -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
        Some(why),
    )
}

#[cfg(test)]
impl Writer {
    /// A writer whose store has already closed, for routes that never reach it.
    pub(crate) fn closed() -> Self {
        let (work, _) = mpsc::channel();
        Self {
            work,
            committed: watch::channel(0).1,
            path: PathBuf::from("/nonexistent/bazhen.db"),
            file: None,
            epoch: None,
            host: None,
            owners: Arc::new([]),
            kinds: Arc::new(Kinds::core()),
            sent: std::sync::Arc::default(),
        }
    }
}

#[cfg(feature = "testing")]
impl Writer {
    /// How many jobs have been sent to the writer so far.
    pub(crate) fn jobs_sent(&self) -> u64 {
        self.sent.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Thread {
    /// Closes the store once the work sent before this is done, and waits for that. Work sent
    /// after is refused as [`Closed`].
    pub(crate) fn finish(self) {
        let _ = self.work.send(Work::Close);
        if self.thread.join().is_err() {
            tracing::error!("bazhen: the store's writer panicked");
        }
    }
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::events::DevicePaired;
    use bazhen_protocol::ids::DeviceId;
    use bazhen_store::{AppendError, NewEvent};

    use super::*;
    use crate::testing::{TempDir, runtime};

    fn created(n: u8) -> NewEvent {
        NewEvent::DevicePaired {
            device: DeviceId::mint(1, [n; 16]),
            payload: DevicePaired {
                name: "phone".to_owned(),
            },
        }
    }

    fn open(dir: &TempDir) -> (Writer, Thread) {
        let path = dir.path().join("bazhen.db");
        start(Store::open(&path).unwrap(), &path).unwrap()
    }

    /// Commits one event through `writer`, which says the store committed it.
    fn commit_one(writer: &Writer, n: u8) {
        runtime()
            .block_on(writer.run(move |store| store.write(|w| w.append(&created(n)))))
            .unwrap()
            .unwrap();
    }

    /// Whether `read` is refused as `SQLite` refuses a file it can't open, saying `why`.
    fn refused_saying(read: rusqlite::Result<Reader>, why: &str) -> bool {
        matches!(
            read,
            Err(rusqlite::Error::SqliteFailure(err, Some(said)))
                if err.code == rusqlite::ErrorCode::CannotOpen && said.contains(why)
        )
    }

    #[test]
    fn opens_a_reader_on_the_store_it_writes_holding_each_commit() {
        let dir = TempDir::new("writer-reader");
        let (writer, thread) = open(&dir);
        commit_one(&writer, 1);
        let newest = writer
            .reader()
            .and_then(|reader| reader.reads().latest_event_id());
        assert_eq!(newest.ok(), Some(*writer.committed().borrow()));
        thread.finish();
    }

    /// A new store made at the path, by a second daemon, a reinstall or a user, opens and reads
    /// without error, and knows nothing the store holds.
    #[test]
    fn refuses_a_reader_once_a_new_store_is_made_at_its_path() {
        let dir = TempDir::new("writer-remade");
        let (writer, thread) = open(&dir);
        commit_one(&writer, 1);
        std::fs::remove_dir_all(dir.path()).unwrap();
        std::fs::create_dir_all(dir.path()).unwrap();
        drop(Store::open(&dir.path().join("bazhen.db")).unwrap());
        assert!(refused_saying(
            writer.reader(),
            "isn't the one the daemon opened"
        ));
        thread.finish();
    }

    /// Another store put at the path as the daemon starts, after the store opened and before the
    /// writer read which file is at the path, is taken for the store's, and holds as many events.
    #[test]
    fn refuses_a_reader_on_another_store_taken_for_its_own_as_it_starts() {
        let dir = TempDir::new("writer-other");
        let path = dir.path().join("bazhen.db");
        let other = dir.path().join("other.db");
        drop(Store::open(&other).unwrap());
        let (writer, thread) = start(Store::open(&path).unwrap(), &other).unwrap();
        assert!(refused_saying(writer.reader(), "is another store"));
        thread.finish();
    }

    /// A file put at the path as the daemon starts, after the store opened and before the writer
    /// read which file is at the path, is taken for the store's, yet holds less than it commits.
    #[test]
    fn refuses_a_reader_on_a_file_at_its_path_older_than_the_store() {
        let dir = TempDir::new("writer-older");
        let path = dir.path().join("bazhen.db");
        let older = dir.path().join("older.db");
        drop(Store::open(&path).unwrap());
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute("VACUUM INTO ?1", [older.to_str().unwrap()])
            .unwrap();
        let (writer, thread) = start(Store::open(&path).unwrap(), &older).unwrap();
        commit_one(&writer, 1);
        assert!(refused_saying(
            writer.reader(),
            "reads older than the store"
        ));
        thread.finish();
    }

    #[test]
    fn wakes_watchers_on_a_commit_that_adds_an_event_and_on_nothing_else() {
        let dir = TempDir::new("writer-commits");
        let (writer, thread) = open(&dir);
        runtime().block_on(async {
            let mut committed = writer.committed();
            let failed: Result<u64, AppendError> = writer
                .run(|store| {
                    store.write(|w| {
                        w.append(&created(1))?;
                        Err(AppendError::NoHost)
                    })
                })
                .await
                .unwrap();
            assert!(failed.is_err());
            writer.run(|_| ()).await.unwrap();
            assert!(!committed.has_changed().unwrap());
            let id = writer
                .run(|store| store.write(|w| w.append(&created(2))))
                .await
                .unwrap()
                .unwrap();
            assert!(committed.has_changed().unwrap());
            assert_eq!(*committed.borrow_and_update(), id);
        });
        thread.finish();
    }

    #[test]
    fn reads_what_was_committed_on_a_connection_of_its_own() {
        let dir = TempDir::new("writer-reader");
        let (writer, thread) = open(&dir);
        let id = runtime()
            .block_on(writer.run(|store| store.write(|w| w.append(&created(1)))))
            .unwrap()
            .unwrap();
        assert_eq!(
            writer.reader().unwrap().reads().latest_event_id().unwrap(),
            id
        );
        thread.finish();
    }

    #[test]
    fn finishes_the_work_sent_before_it_closes_and_refuses_what_comes_after() {
        let dir = TempDir::new("writer-close");
        let (writer, thread) = open(&dir);
        let runtime = runtime();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let mut held = std::pin::pin!(writer.run(move |_| gate.recv().is_ok()));
        let mut before = std::pin::pin!(writer.run(|store| store.write(|w| w.append(&created(1)))));
        // Polled once, each job is queued, the first holding the writer until it is released, so
        // the second can't have been answered; then the store is closed behind them.
        runtime.block_on(async {
            tokio::select! {
                biased;
                _ = &mut held => panic!("released before it was let go"),
                _ = &mut before => panic!("answered before the writer was asked to close"),
                () = std::future::ready(()) => {}
            }
        });
        release.send(()).unwrap();
        thread.finish();
        assert!(matches!(runtime.block_on(held), Ok(true)));
        assert!(matches!(runtime.block_on(before), Ok(Ok(1))));
        assert!(runtime.block_on(writer.run(|_| ())).is_err());
    }
}
